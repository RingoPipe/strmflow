import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { FmListResp, FmStorageMedium } from '../../../types/filemanager';
import { fileManagerApi } from '../../../api/filemanager';
import { makeFmEntry, makeMedium } from '../../../test/fixtures';
import {
  buildFmListRequest,
  buildFmSearchRequest,
  isMissingLocalRoot,
} from './file-pane-loader/helpers';
import { useFilePaneLoader } from './useFilePaneLoader';
import { getToasts } from '../../../stores/toastStore';

const localMedium = makeMedium({
  id: 'local:/data/strm',
  medium: 'local',
  drive_id: '',
  root_path: '/data/strm',
  exists: true,
});

const missingLocalMedium = makeMedium({
  id: 'local:/data/missing',
  medium: 'local',
  drive_id: '',
  root_path: '/data/missing',
  exists: false,
});

const gdriveMedium = makeMedium({
  id: 'gdrive:drv-1',
  medium: 'gdrive',
  group: 'gdrive',
  drive_id: 'drv-1',
  root_path: '/',
});

function makeListing(overrides: Partial<FmListResp> = {}): FmListResp {
  return {
    medium: 'local',
    drive_id: '',
    current_path: '/data/strm',
    current_id: '/data/strm',
    source: 'local',
    read_only: false,
    breadcrumbs: [{ name: 'STRM', path: '/data/strm', id: '/data/strm' }],
    entries: [makeFmEntry({ id: 'e1', name: 'Movie.mkv', path: '/data/strm/Movie.mkv' })],
    ...overrides,
  };
}

function deferred<T>() {
  let resolve!: (val: T) => void;
  let reject!: (err: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe('useFilePaneLoader', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('loads directory on mount, updates listing/pathDraft/location, and reloads on reloadSignal', async () => {
    const initialListing = makeListing();
    const updatedListing = makeListing({
      entries: [makeFmEntry({ id: 'e2', name: 'New.mkv', path: '/data/strm/New.mkv' })],
    });
    const fmListSpy = vi
      .spyOn(fileManagerApi, 'fmList')
      .mockResolvedValueOnce(initialListing)
      .mockResolvedValueOnce(updatedListing);

    const onLocationChange = vi.fn();
    const onMediaChanged = vi.fn().mockResolvedValue(undefined);
    const onResetSelection = vi.fn();

    const { result, rerender } = renderHook(
      ({ medium, reloadSignal }: { medium: FmStorageMedium | null; reloadSignal: number }) =>
        useFilePaneLoader({
          activeMedium: medium,
          reloadSignal,
          kindFilter: 'all',
          onLocationChange,
          onMediaChanged,
          onResetSelection,
        }),
      { initialProps: { medium: localMedium as FmStorageMedium | null, reloadSignal: 0 } }
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
      expect(result.current.listing).toEqual(initialListing);
    });

    expect(result.current.pathDraft).toBe('/data/strm');
    expect(result.current.error).toBe('');
    expect(onResetSelection).toHaveBeenCalled();
    expect(onLocationChange).toHaveBeenCalledWith({
      mediumId: 'local:/data/strm',
      medium: 'local',
      driveId: '',
      path: '/data/strm',
      folderId: '/data/strm',
      readOnly: false,
    });

    // Incrementing reloadSignal reloads the current directory
    rerender({ medium: localMedium, reloadSignal: 1 });
    await waitFor(() => {
      expect(result.current.listing).toEqual(updatedListing);
    });
    expect(fmListSpy).toHaveBeenCalledTimes(2);
  });

  it('aborts in-flight requests on superseded loadDirectory and unmount, and surfaces non-abort errors', async () => {
    const first = deferred<FmListResp>();
    const second = deferred<FmListResp>();
    const signals: AbortSignal[] = [];

    const fmListSpy = vi.spyOn(fileManagerApi, 'fmList').mockImplementation((_params, opts) => {
      if (opts?.signal) signals.push(opts.signal);
      if (signals.length === 1) return first.promise;
      if (signals.length === 2) return second.promise;
      return Promise.reject(new Error('permission denied'));
    });

    const onLocationChange = vi.fn();
    const { result, unmount } = renderHook(() =>
      useFilePaneLoader({
        activeMedium: localMedium,
        reloadSignal: 0,
        kindFilter: 'all',
        onLocationChange,
        onMediaChanged: vi.fn().mockResolvedValue(undefined),
        onResetSelection: vi.fn(),
      })
    );

    await waitFor(() => {
      expect(fmListSpy).toHaveBeenCalledTimes(1);
      expect(result.current.loading).toBe(true);
    });

    // Trigger a newer load before the first resolves -> aborts first signal
    let secondCall!: Promise<boolean>;
    act(() => {
      secondCall = result.current.loadDirectory(localMedium, { path: '/data/strm/Sub' });
    });
    expect(signals[0].aborted).toBe(true);
    expect(signals[1].aborted).toBe(false);

    // Stale first rejection with AbortError is ignored
    const abortErr = new DOMException('Aborted', 'AbortError');
    await act(async () => {
      first.reject(abortErr);
      await Promise.resolve();
    });
    expect(result.current.error).toBe('');
    expect(result.current.loading).toBe(true);

    // Resolve second request -> updates state
    const subListing = makeListing({
      current_path: '/data/strm/Sub',
      current_id: '/data/strm/Sub',
    });
    await act(async () => {
      second.resolve(subListing);
      await secondCall;
    });
    expect(result.current.loading).toBe(false);
    expect(result.current.listing).toEqual(subListing);

    // Third call fails with non-abort error -> surfaces error state
    await act(async () => {
      await result.current.loadDirectory(localMedium, { path: '/data/strm/Forbidden' });
    });
    expect(result.current.loading).toBe(false);
    expect(result.current.error).toBe('permission denied');

    // Start a pending request and unmount -> signal is aborted on cleanup
    const third = deferred<FmListResp>();
    fmListSpy.mockImplementationOnce((_params, opts) => {
      if (opts?.signal) signals.push(opts.signal);
      return third.promise;
    });
    act(() => {
      void result.current.loadDirectory(localMedium, { path: '/data/strm/Pending' });
    });
    const lastSignal = signals[signals.length - 1];
    expect(lastSignal.aborted).toBe(false);
    unmount();
    expect(lastSignal.aborted).toBe(true);
  });

  it('handles missing local root, refreshCurrent, and handleInitMissingRoot', async () => {
    const fmListSpy = vi.spyOn(fileManagerApi, 'fmList');
    const fmInitRootSpy = vi
      .spyOn(fileManagerApi, 'fmInitRoot')
      .mockResolvedValue({ ok: true, path: '/data/missing' });
    const onLocationChange = vi.fn();
    const onMediaChanged = vi.fn().mockResolvedValue(undefined);

    const { result } = renderHook(() =>
      useFilePaneLoader({
        activeMedium: missingLocalMedium,
        reloadSignal: 0,
        kindFilter: 'all',
        onLocationChange,
        onMediaChanged,
        onResetSelection: vi.fn(),
      })
    );

    await waitFor(() => {
      expect(result.current.isMissingRoot).toBe(true);
      expect(result.current.pathDraft).toBe('/data/missing');
    });
    expect(fmListSpy).not.toHaveBeenCalled();
    expect(onLocationChange).toHaveBeenCalledWith(null);

    // refreshCurrent on missing root delegates to onMediaChanged
    await act(async () => {
      await result.current.refreshCurrent(false);
    });
    expect(onMediaChanged).toHaveBeenCalledTimes(1);

    // handleInitMissingRoot creates directory, notifies success, and refreshes media
    await act(async () => {
      await result.current.handleInitMissingRoot();
    });
    expect(fmInitRootSpy).toHaveBeenCalledWith('/data/missing');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已创建本地目录：/data/missing' })
    );
    expect(onMediaChanged).toHaveBeenCalledTimes(2);
    expect(result.current.initializingRoot).toBe(false);

    // Error during init notifies error
    fmInitRootSpy.mockRejectedValueOnce(new Error('disk full'));
    await act(async () => {
      await result.current.handleInitMissingRoot();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'disk full' })
    );
  });

  it('supports force-live GDrive refresh and global search with cancellation and error handling', async () => {
    const gdListing = makeListing({
      medium: 'gdrive',
      drive_id: 'drv-1',
      current_path: '/Movies',
      current_id: 'folder-1',
      source: 'tree',
    });
    const fmListSpy = vi.spyOn(fileManagerApi, 'fmList').mockResolvedValue(gdListing);
    const searchDeferred = deferred<{
      medium: string;
      query: string;
      truncated: boolean;
      entries: ReturnType<typeof makeFmEntry>[];
    }>();
    const searchSignals: AbortSignal[] = [];

    const fmSearchSpy = vi.spyOn(fileManagerApi, 'fmSearch').mockImplementation((_params, opts) => {
      if (opts?.signal) searchSignals.push(opts.signal);
      if (searchSignals.length === 1) return searchDeferred.promise;
      if (searchSignals.length === 2) {
        return Promise.resolve({
          medium: 'gdrive',
          query: 'Avatar',
          truncated: false,
          entries: [makeFmEntry({ id: 's1', name: 'Avatar.mkv', path: '/Movies/Avatar.mkv' })],
        });
      }
      return Promise.reject(new Error('search timeout'));
    });
    const { result } = renderHook(() =>
      useFilePaneLoader({
        activeMedium: gdriveMedium,
        reloadSignal: 0,
        kindFilter: 'video',
        onLocationChange: vi.fn(),
        onMediaChanged: vi.fn().mockResolvedValue(undefined),
        onResetSelection: vi.fn(),
      })
    );

    await waitFor(() => {
      expect(result.current.listing).toEqual(gdListing);
    });

    // Force live refresh notifies user and sends live=true
    await act(async () => {
      await result.current.refreshCurrent(true);
    });
    expect(fmListSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        medium: 'gdrive',
        drive_id: 'drv-1',
        folder_id: 'folder-1',
        live: true,
      }),
      expect.objectContaining({ signal: expect.any(AbortSignal) })
    );
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已通过 Google Drive API 实时同步当前目录' })
    );

    // First global search starts, then is superseded by second search
    act(() => {
      result.current.setSearchInput('Incep');
    });
    act(() => {
      void result.current.handleGlobalSearch();
    });
    expect(searchSignals).toHaveLength(1);
    expect(result.current.searchingGlobal).toBe(true);

    act(() => {
      result.current.setSearchInput('  Avatar  ');
    });
    await act(async () => {
      await result.current.handleGlobalSearch();
    });
    expect(searchSignals[0].aborted).toBe(true);
    expect(fmSearchSpy).toHaveBeenLastCalledWith(
      {
        medium: 'gdrive',
        drive_id: 'drv-1',
        root_path: '/Movies',
        q: 'Avatar',
        kind: 'video',
        limit: 200,
      },
      expect.objectContaining({ signal: expect.any(AbortSignal) })
    );
    expect(result.current.globalResults).toEqual({
      query: 'Avatar',
      truncated: false,
      entries: [expect.objectContaining({ id: 's1', name: 'Avatar.mkv' })],
    });
    expect(result.current.searchingGlobal).toBe(false);

    // Blank search clears globalResults
    act(() => {
      result.current.setSearchInput('   ');
    });
    await act(async () => {
      await result.current.handleGlobalSearch();
    });
    expect(result.current.globalResults).toBeNull();

    // Failed search notifies error
    act(() => {
      result.current.setSearchInput('FailQuery');
    });
    await act(async () => {
      await result.current.handleGlobalSearch();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'search timeout' })
    );
    expect(result.current.searchingGlobal).toBe(false);
  });

  it('preserves liveMode on reloadSignal for Google Drive panes without triggering extra loads on toggle', async () => {
    const gdListing = makeListing({
      medium: 'gdrive',
      drive_id: 'drv-1',
      current_path: '/Movies',
      current_id: 'folder-1',
      source: 'live',
    });
    const fmListSpy = vi.spyOn(fileManagerApi, 'fmList').mockResolvedValue(gdListing);

    const { result, rerender } = renderHook(
      ({ medium, reloadSignal }: { medium: FmStorageMedium | null; reloadSignal: number }) =>
        useFilePaneLoader({
          activeMedium: medium,
          reloadSignal,
          kindFilter: 'all',
          onLocationChange: vi.fn(),
          onMediaChanged: vi.fn().mockResolvedValue(undefined),
          onResetSelection: vi.fn(),
        }),
      { initialProps: { medium: gdriveMedium as FmStorageMedium | null, reloadSignal: 0 } }
    );

    await waitFor(() => {
      expect(result.current.listing).toEqual(gdListing);
    });
    expect(fmListSpy).toHaveBeenCalledTimes(1);
    expect(fmListSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ medium: 'gdrive', live: false }),
      expect.objectContaining({ signal: expect.any(AbortSignal) })
    );

    // Enable liveMode: should not spuriously reload by itself
    act(() => {
      result.current.setLiveMode(true);
    });
    expect(fmListSpy).toHaveBeenCalledTimes(1);

    // Increment reloadSignal while liveMode is true -> sends live: true
    rerender({ medium: gdriveMedium, reloadSignal: 1 });
    await waitFor(() => {
      expect(fmListSpy).toHaveBeenCalledTimes(2);
    });
    expect(fmListSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        medium: 'gdrive',
        drive_id: 'drv-1',
        folder_id: 'folder-1',
        live: true,
      }),
      expect.objectContaining({ signal: expect.any(AbortSignal) })
    );

    // Disable liveMode: should not trigger reloadSignal effect even when reloadSignal > 0
    act(() => {
      result.current.setLiveMode(false);
    });
    expect(fmListSpy).toHaveBeenCalledTimes(2);

    // Increment reloadSignal while liveMode is false -> sends live: false
    rerender({ medium: gdriveMedium, reloadSignal: 2 });
    await waitFor(() => {
      expect(fmListSpy).toHaveBeenCalledTimes(3);
    });
    expect(fmListSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        medium: 'gdrive',
        drive_id: 'drv-1',
        folder_id: 'folder-1',
        live: false,
      }),
      expect.objectContaining({ signal: expect.any(AbortSignal) })
    );
  });

  it('cancels in-flight global search on loadDirectory and medium switch so stale results never appear', async () => {
    const localListing = makeListing();
    const gdriveListing = makeListing({
      medium: 'gdrive',
      drive_id: 'drv-1',
      current_path: '/Movies',
      current_id: 'folder-1',
      source: 'tree',
    });
    vi.spyOn(fileManagerApi, 'fmList').mockImplementation(async (params) =>
      params.medium === 'gdrive' ? gdriveListing : localListing
    );

    const firstSearch = deferred<{
      medium: string;
      query: string;
      truncated: boolean;
      entries: ReturnType<typeof makeFmEntry>[];
    }>();
    const secondSearch = deferred<{
      medium: string;
      query: string;
      truncated: boolean;
      entries: ReturnType<typeof makeFmEntry>[];
    }>();
    const searchSignals: AbortSignal[] = [];

    vi.spyOn(fileManagerApi, 'fmSearch').mockImplementation((_params, opts) => {
      if (opts?.signal) searchSignals.push(opts.signal);
      return searchSignals.length === 1 ? firstSearch.promise : secondSearch.promise;
    });
    const { result, rerender } = renderHook(
      ({ medium }: { medium: FmStorageMedium | null }) =>
        useFilePaneLoader({
          activeMedium: medium,
          reloadSignal: 0,
          kindFilter: 'all',
          onLocationChange: vi.fn(),
          onMediaChanged: vi.fn().mockResolvedValue(undefined),
          onResetSelection: vi.fn(),
        }),
      { initialProps: { medium: localMedium as FmStorageMedium | null } }
    );

    await waitFor(() => {
      expect(result.current.listing).toEqual(localListing);
    });

    // Start global search on localMedium, then navigate to another directory before it settles
    act(() => {
      result.current.setSearchInput('StaleDirQuery');
    });
    act(() => {
      void result.current.handleGlobalSearch();
    });
    expect(searchSignals).toHaveLength(1);
    expect(searchSignals[0].aborted).toBe(false);
    expect(result.current.searchingGlobal).toBe(true);

    await act(async () => {
      await result.current.loadDirectory(localMedium, { path: '/data/strm/Other' });
    });
    expect(searchSignals[0].aborted).toBe(true);
    expect(result.current.searchingGlobal).toBe(false);
    expect(result.current.globalResults).toBeNull();

    // Even if the cancelled search resolves late, stale results are ignored
    await act(async () => {
      firstSearch.resolve({
        medium: 'local',
        query: 'StaleDirQuery',
        truncated: false,
        entries: [makeFmEntry({ id: 'stale-1', name: 'Stale.mkv', path: '/data/strm/Stale.mkv' })],
      });
      await Promise.resolve();
    });
    expect(result.current.globalResults).toBeNull();
    expect(result.current.searchingGlobal).toBe(false);

    // Start another global search, then switch activeMedium before it finishes
    act(() => {
      result.current.setSearchInput('DriveASearch');
    });
    act(() => {
      void result.current.handleGlobalSearch();
    });
    expect(searchSignals).toHaveLength(2);
    expect(searchSignals[1].aborted).toBe(false);
    expect(result.current.searchingGlobal).toBe(true);

    rerender({ medium: gdriveMedium });
    await waitFor(() => {
      expect(result.current.listing).toEqual(gdriveListing);
    });
    expect(searchSignals[1].aborted).toBe(true);
    expect(result.current.searchingGlobal).toBe(false);
    expect(result.current.globalResults).toBeNull();

    // Late resolution from previous medium is ignored
    await act(async () => {
      secondSearch.resolve({
        medium: 'local',
        query: 'DriveASearch',
        truncated: false,
        entries: [
          makeFmEntry({ id: 'stale-2', name: 'OldDrive.mkv', path: '/data/strm/OldDrive.mkv' }),
        ],
      });
      await Promise.resolve();
    });
    expect(result.current.globalResults).toBeNull();
    expect(getToasts()).toHaveLength(0);
  });

  it('builds list/search requests and detects missing local roots in loader helpers', () => {
    expect(isMissingLocalRoot(null)).toBe(false);
    expect(isMissingLocalRoot(localMedium)).toBe(false);
    expect(isMissingLocalRoot(missingLocalMedium)).toBe(true);
    expect(isMissingLocalRoot(gdriveMedium)).toBe(false);

    expect(buildFmListRequest(localMedium, undefined, true)).toEqual({
      medium: 'local',
      drive_id: '',
      path: '/data/strm',
      folder_id: '',
      live: false,
    });
    expect(buildFmListRequest(localMedium, { path: '/data/strm/剧集' }, true)).toEqual({
      medium: 'local',
      drive_id: '',
      path: '/data/strm/剧集',
      folder_id: '',
      live: false,
    });
    expect(buildFmListRequest(gdriveMedium, undefined, true)).toEqual({
      medium: 'gdrive',
      drive_id: 'drv-1',
      path: '',
      folder_id: '',
      live: true,
    });
    expect(buildFmListRequest(gdriveMedium, { folderId: 'fld-9', live: false }, true)).toEqual({
      medium: 'gdrive',
      drive_id: 'drv-1',
      path: '',
      folder_id: 'fld-9',
      live: false,
    });

    expect(
      buildFmSearchRequest({
        medium: localMedium,
        currentPath: undefined,
        query: '进击的巨人',
        kindFilter: 'video',
      })
    ).toEqual({
      medium: 'local',
      drive_id: '',
      root_path: '/data/strm',
      q: '进击的巨人',
      kind: 'video',
      limit: 200,
    });
    expect(
      buildFmSearchRequest({
        medium: localMedium,
        currentPath: '/data/strm/动漫',
        query: '剧集',
        kindFilter: 'all',
      })
    ).toEqual({
      medium: 'local',
      drive_id: '',
      root_path: '/data/strm/动漫',
      q: '剧集',
      kind: 'all',
      limit: 200,
    });
  });

  it('omits live-sync toast on failed refreshCurrent(true), aborts on medium clear, and supports cancelGlobalSearch', async () => {
    const gdListing = makeListing({
      medium: 'gdrive',
      drive_id: 'drv-1',
      current_path: '/Movies',
      current_id: 'folder-1',
      source: 'tree',
    });
    const listSignals: AbortSignal[] = [];
    const pendingLoad = deferred<FmListResp>();
    let callCount = 0;

    vi.spyOn(fileManagerApi, 'fmList').mockImplementation((_params, opts) => {
      callCount += 1;
      if (opts?.signal) listSignals.push(opts.signal);
      if (callCount === 1) return Promise.resolve(gdListing);
      if (callCount === 2) return Promise.reject(new Error('quota exceeded'));
      return pendingLoad.promise;
    });

    const pendingSearch = deferred<{
      medium: string;
      query: string;
      truncated: boolean;
      entries: ReturnType<typeof makeFmEntry>[];
    }>();
    const searchSignals: AbortSignal[] = [];
    vi.spyOn(fileManagerApi, 'fmSearch').mockImplementation((_params, opts) => {
      if (opts?.signal) searchSignals.push(opts.signal);
      return pendingSearch.promise;
    });

    const onLocationChange = vi.fn();
    const { result, rerender } = renderHook(
      ({ medium }: { medium: FmStorageMedium | null }) =>
        useFilePaneLoader({
          activeMedium: medium,
          reloadSignal: 0,
          kindFilter: 'all',
          onLocationChange,
          onMediaChanged: vi.fn().mockResolvedValue(undefined),
          onResetSelection: vi.fn(),
        }),
      { initialProps: { medium: gdriveMedium as FmStorageMedium | null } }
    );

    await waitFor(() => {
      expect(result.current.listing).toEqual(gdListing);
    });

    // Failed force-live refresh must not toast live sync success
    await act(async () => {
      await result.current.refreshCurrent(true);
    });
    expect(result.current.error).toBe('quota exceeded');
    expect(getToasts()).toHaveLength(0);

    // Explicit cancelGlobalSearch aborts in-flight search and clears state
    act(() => {
      result.current.setSearchInput('Dune');
    });
    act(() => {
      void result.current.handleGlobalSearch();
    });
    expect(searchSignals).toHaveLength(1);
    expect(result.current.searchingGlobal).toBe(true);

    act(() => {
      result.current.cancelGlobalSearch();
    });
    expect(searchSignals[0].aborted).toBe(true);
    expect(result.current.searchingGlobal).toBe(false);
    expect(result.current.globalResults).toBeNull();

    // Clearing activeMedium to null aborts any in-flight load and resets pane state
    act(() => {
      void result.current.loadDirectory(gdriveMedium, { folderId: 'folder-2' });
    });
    const inFlightSignal = listSignals[listSignals.length - 1];
    expect(inFlightSignal.aborted).toBe(false);

    rerender({ medium: null });
    expect(inFlightSignal.aborted).toBe(true);
    expect(result.current.listing).toBeNull();
    expect(result.current.error).toBe('');
    expect(result.current.loading).toBe(false);
    expect(onLocationChange).toHaveBeenLastCalledWith(null);
  });
});
