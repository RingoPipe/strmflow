import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { drivesApi } from '../../api/drives';
import {
  defaultCloudTreeLoader,
  useCloudTreeBrowser,
  type CloudTreeLoadResult,
  type CloudTreeNodeLoader,
} from './useCloudTreeBrowser';

interface SimpleNode {
  id: string;
  name: string;
  is_dir: boolean;
}

describe('useCloudTreeBrowser', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('initializes with default options when called with no arguments', () => {
    const { result } = renderHook(() => useCloudTreeBrowser());
    expect(result.current.rootId).toBe('');
    expect(result.current.currentPath).toBe('/');
    expect(result.current.breadcrumbs).toEqual([]);
    expect(result.current.items).toEqual([]);
    expect(result.current.loading).toBe(false);
  });

  it('returns false without calling loader when nextRootId is empty', async () => {
    const loader = vi.fn<CloudTreeNodeLoader<SimpleNode>>();
    const { result } = renderHook(() => useCloudTreeBrowser({ loader }));

    let ok = true;
    await act(async () => {
      ok = await result.current.browse('', 'Empty');
    });

    expect(ok).toBe(false);
    expect(loader).not.toHaveBeenCalled();
    expect(result.current.loading).toBe(false);
  });

  it('browses root and nested folders, appends and truncates breadcrumbs, and supports reset', async () => {
    const loader = vi.fn<CloudTreeNodeLoader<SimpleNode>>(async ({ folderId }) => {
      if (folderId === 'drv-1') {
        return {
          currentPath: '/',
          items: [{ id: 'f-movies', name: 'Movies', is_dir: true }],
        };
      }
      if (folderId === 'f-movies') {
        return {
          currentPath: '/Movies',
          items: [{ id: 'f-4k', name: '4K', is_dir: true }],
        };
      }
      return {
        currentPath: '/Movies/4K',
        items: [],
      };
    });

    const { result } = renderHook(() => useCloudTreeBrowser({ loader }));

    await act(async () => {
      const ok = await result.current.browse('drv-1', 'Team Drive');
      expect(ok).toBe(true);
    });

    expect(result.current.rootId).toBe('drv-1');
    expect(result.current.currentPath).toBe('/');
    expect(result.current.breadcrumbs).toEqual([{ id: 'drv-1', name: 'Team Drive' }]);
    expect(result.current.items).toEqual([{ id: 'f-movies', name: 'Movies', is_dir: true }]);

    await act(async () => {
      await result.current.browse('drv-1', 'Team Drive', 'f-movies', 'Movies');
    });
    expect(result.current.currentPath).toBe('/Movies');
    expect(result.current.breadcrumbs).toEqual([
      { id: 'drv-1', name: 'Team Drive' },
      { id: 'f-movies', name: 'Movies' },
    ]);

    await act(async () => {
      await result.current.browse('drv-1', 'Team Drive', 'f-4k', '4K');
    });
    expect(result.current.breadcrumbs).toEqual([
      { id: 'drv-1', name: 'Team Drive' },
      { id: 'f-movies', name: 'Movies' },
      { id: 'f-4k', name: '4K' },
    ]);

    // Navigating back to an earlier breadcrumb truncates deeper crumbs
    await act(async () => {
      await result.current.browse('drv-1', 'Team Drive', 'f-movies', 'Movies');
    });
    expect(result.current.breadcrumbs).toEqual([
      { id: 'drv-1', name: 'Team Drive' },
      { id: 'f-movies', name: 'Movies' },
    ]);

    act(() => {
      result.current.reset();
    });
    expect(result.current.currentPath).toBe('/');
    expect(result.current.breadcrumbs).toEqual([]);
    expect(result.current.items).toEqual([]);
    expect(result.current.loading).toBe(false);
  });

  it('aborts superseded requests and ignores stale out-of-order responses', async () => {
    const signals: AbortSignal[] = [];
    let resolveFirst!: (val: CloudTreeLoadResult<SimpleNode>) => void;
    let resolveSecond!: (val: CloudTreeLoadResult<SimpleNode>) => void;

    const loader = vi.fn<CloudTreeNodeLoader<SimpleNode>>(({ folderId, signal }) => {
      if (signal) signals.push(signal);
      return new Promise((resolve) => {
        if (folderId === 'drv-1') {
          resolveFirst = resolve;
        } else {
          resolveSecond = resolve;
        }
      });
    });

    const { result } = renderHook(() => useCloudTreeBrowser({ loader }));

    let p1!: Promise<boolean>;
    let p2!: Promise<boolean>;
    act(() => {
      p1 = result.current.browse('drv-1', 'Drive 1');
      p2 = result.current.browse('drv-2', 'Drive 2');
    });

    expect(signals[0]?.aborted).toBe(true);
    expect(signals[1]?.aborted).toBe(false);

    await act(async () => {
      resolveSecond({ currentPath: '/D2', items: [{ id: 'n2', name: 'D2', is_dir: true }] });
      expect(await p2).toBe(true);
    });

    await act(async () => {
      resolveFirst({ currentPath: '/D1', items: [{ id: 'n1', name: 'D1', is_dir: true }] });
      expect(await p1).toBe(false);
    });

    expect(result.current.currentPath).toBe('/D2');
    expect(result.current.items).toEqual([{ id: 'n2', name: 'D2', is_dir: true }]);
    expect(result.current.loading).toBe(false);
  });

  it('suppresses AbortError, forwards real errors to onError, and aborts active request on unmount', async () => {
    const onError = vi.fn();
    let capturedSignal: AbortSignal | undefined;

    const loader = vi
      .fn<CloudTreeNodeLoader<SimpleNode>>()
      .mockRejectedValueOnce(new DOMException('aborted', 'AbortError'))
      .mockRejectedValueOnce(new Error('Drive API 500'))
      .mockImplementationOnce(({ signal }) => {
        capturedSignal = signal;
        return new Promise(() => {});
      });

    const { result, unmount } = renderHook(() => useCloudTreeBrowser({ loader, onError }));

    await act(async () => {
      expect(await result.current.browse('drv-1', 'Drive 1')).toBe(false);
    });
    expect(onError).not.toHaveBeenCalled();

    await act(async () => {
      expect(await result.current.browse('drv-1', 'Drive 1')).toBe(false);
    });
    expect(onError).toHaveBeenCalledTimes(1);
    expect(onError.mock.calls[0][0].message).toBe('Drive API 500');
    expect(result.current.loading).toBe(false);

    act(() => {
      void result.current.browse('drv-1', 'Drive 1');
    });
    expect(capturedSignal?.aborted).toBe(false);
    unmount();
    expect(capturedSignal?.aborted).toBe(true);
  });

  it('defaultCloudTreeLoader delegates to api.browseTree with fallback parent id', async () => {
    const browseSpy = vi.spyOn(drivesApi, 'browseTree').mockResolvedValue({
      parent_id: 'drv-1',
      current_path: '/Anime',
      items: [
        {
          id: 'c1',
          drive_id: 'drv-1',
          parent_id: 'drv-1',
          name: 'Frieren',
          is_dir: true,
          mime_type: 'application/vnd.google-apps.folder',
          md5_checksum: '',
          size: 0,
          modified_time: 1700000000,
        },
      ],
    });

    const controller = new AbortController();
    const res = await defaultCloudTreeLoader({
      rootId: 'drv-1',
      folderId: '',
      signal: controller.signal,
    });

    expect(browseSpy).toHaveBeenCalledWith('drv-1', 'drv-1', { signal: controller.signal });
    expect(res.currentPath).toBe('/Anime');
    expect(res.items).toHaveLength(1);

    await defaultCloudTreeLoader({
      rootId: 'drv-1',
      folderId: 'folder-sub',
      signal: controller.signal,
    });
    expect(browseSpy).toHaveBeenLastCalledWith('drv-1', 'folder-sub', {
      signal: controller.signal,
    });
  });

  it('falls back to nextRootId when rootLabel is empty, resets breadcrumbs when navigating to rootId, and preserves breadcrumbs when folderLabel is empty', async () => {
    const loader = vi.fn<CloudTreeNodeLoader<SimpleNode>>(async ({ folderId }) => ({
      currentPath: folderId === 'drv-1' ? '/' : `/${folderId}`,
      items: [],
    }));

    const { result } = renderHook(() => useCloudTreeBrowser({ initialRootId: 'drv-init', loader }));
    expect(result.current.rootId).toBe('drv-init');

    act(() => {
      result.current.setRootId('drv-manual');
    });
    expect(result.current.rootId).toBe('drv-manual');

    await act(async () => {
      await result.current.browse('drv-1', '');
    });
    expect(result.current.breadcrumbs).toEqual([{ id: 'drv-1', name: 'drv-1' }]);

    await act(async () => {
      await result.current.browse('drv-1', 'Drive 1', 'f-sub', 'Sub');
    });
    expect(result.current.breadcrumbs).toEqual([
      { id: 'drv-1', name: 'drv-1' },
      { id: 'f-sub', name: 'Sub' },
    ]);

    // Empty folderLabel keeps existing breadcrumbs intact while still updating path/items
    await act(async () => {
      await result.current.browse('drv-1', 'Drive 1', 'f-hidden', '');
    });
    expect(result.current.currentPath).toBe('/f-hidden');
    expect(result.current.breadcrumbs).toEqual([
      { id: 'drv-1', name: 'drv-1' },
      { id: 'f-sub', name: 'Sub' },
    ]);

    // Explicitly passing folderId === nextRootId resets breadcrumbs to the root entry
    await act(async () => {
      await result.current.browse('drv-1', 'Drive 1', 'drv-1');
    });
    expect(result.current.breadcrumbs).toEqual([{ id: 'drv-1', name: 'Drive 1' }]);
  });

  it('normalizes non-Error rejections, tolerates omitted onError, and ignores stale rejections', async () => {
    const onError = vi.fn();
    let rejectFirst!: (reason: unknown) => void;
    let resolveSecond!: (val: CloudTreeLoadResult<SimpleNode>) => void;

    const loader = vi
      .fn<CloudTreeNodeLoader<SimpleNode>>()
      .mockRejectedValueOnce('plain string failure')
      .mockImplementationOnce(
        () =>
          new Promise((_, reject) => {
            rejectFirst = reject;
          })
      )
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveSecond = resolve;
          })
      );

    const { result, rerender } = renderHook(
      ({ errorHandler }: { errorHandler?: (err: Error) => void }) =>
        useCloudTreeBrowser({ loader, onError: errorHandler }),
      { initialProps: { errorHandler: onError as ((err: Error) => void) | undefined } }
    );

    await act(async () => {
      expect(await result.current.browse('drv-1', 'Drive 1')).toBe(false);
    });
    expect(onError).toHaveBeenCalledTimes(1);
    expect(onError.mock.calls[0][0]).toBeInstanceOf(Error);
    expect(onError.mock.calls[0][0].message).toBe('plain string failure');

    // Start two overlapping requests; reject the superseded first request while the second is pending
    let p1!: Promise<boolean>;
    let p2!: Promise<boolean>;
    act(() => {
      p1 = result.current.browse('drv-1', 'Drive 1');
      p2 = result.current.browse('drv-2', 'Drive 2');
    });

    await act(async () => {
      rejectFirst(new Error('stale failure'));
      expect(await p1).toBe(false);
    });
    expect(onError).toHaveBeenCalledTimes(1);
    expect(result.current.loading).toBe(true);

    await act(async () => {
      resolveSecond({ currentPath: '/D2', items: [] });
      expect(await p2).toBe(true);
    });
    expect(result.current.loading).toBe(false);
    expect(result.current.currentPath).toBe('/D2');

    // Removing onError still handles rejections cleanly
    loader.mockRejectedValueOnce(new Error('unhandled'));
    rerender({ errorHandler: undefined });
    await act(async () => {
      expect(await result.current.browse('drv-3', 'Drive 3')).toBe(false);
    });
    expect(result.current.loading).toBe(false);
  });

  it('aborts in-flight requests on reset and ignores late resolution after reset', async () => {
    let capturedSignal: AbortSignal | undefined;
    let resolveLate!: (val: CloudTreeLoadResult<SimpleNode>) => void;
    const loader = vi.fn<CloudTreeNodeLoader<SimpleNode>>(({ signal }) => {
      capturedSignal = signal;
      return new Promise((resolve) => {
        resolveLate = resolve;
      });
    });

    const { result } = renderHook(() => useCloudTreeBrowser({ loader }));

    let pending!: Promise<boolean>;
    act(() => {
      pending = result.current.browse('drv-1', 'Drive 1');
    });
    expect(result.current.loading).toBe(true);
    expect(capturedSignal?.aborted).toBe(false);

    act(() => {
      result.current.reset();
    });
    expect(capturedSignal?.aborted).toBe(true);
    expect(result.current.loading).toBe(false);

    await act(async () => {
      resolveLate({
        currentPath: '/Stale',
        items: [{ id: 'stale', name: 'Stale', is_dir: true }],
      });
      expect(await pending).toBe(false);
    });
    expect(result.current.currentPath).toBe('/');
    expect(result.current.items).toEqual([]);
    expect(result.current.breadcrumbs).toEqual([]);
  });

  it('uses latest loader callback across rerenders without changing browse identity', async () => {
    const loaderA = vi.fn<CloudTreeNodeLoader<SimpleNode>>(async () => ({
      currentPath: '/A',
      items: [],
    }));
    const loaderB = vi.fn<CloudTreeNodeLoader<SimpleNode>>(async () => ({
      currentPath: '/B',
      items: [],
    }));

    const { result, rerender } = renderHook(
      ({ loader }: { loader: CloudTreeNodeLoader<SimpleNode> }) => useCloudTreeBrowser({ loader }),
      { initialProps: { loader: loaderA } }
    );

    const initialBrowse = result.current.browse;
    rerender({ loader: loaderB });
    expect(result.current.browse).toBe(initialBrowse);

    await act(async () => {
      await result.current.browse('drv-1', 'Drive 1');
    });
    expect(loaderA).not.toHaveBeenCalled();
    expect(loaderB).toHaveBeenCalledTimes(1);
    expect(result.current.currentPath).toBe('/B');
  });

  it('ignores late loader resolution and rejection after unmount even when loader ignores AbortSignal', async () => {
    const onError = vi.fn();
    let resolveUnmounted!: (val: CloudTreeLoadResult<SimpleNode>) => void;
    let rejectUnmounted!: (reason: unknown) => void;

    const loader1 = vi.fn<CloudTreeNodeLoader<SimpleNode>>(
      () =>
        new Promise((resolve) => {
          resolveUnmounted = resolve;
        })
    );
    const first = renderHook(() => useCloudTreeBrowser({ loader: loader1, onError }));
    let pResolve!: Promise<boolean>;
    act(() => {
      pResolve = first.result.current.browse('drv-1', 'Drive 1');
    });
    first.unmount();
    resolveUnmounted({ currentPath: '/Late', items: [] });
    expect(await pResolve).toBe(false);

    const loader2 = vi.fn<CloudTreeNodeLoader<SimpleNode>>(
      () =>
        new Promise((_, reject) => {
          rejectUnmounted = reject;
        })
    );
    const second = renderHook(() => useCloudTreeBrowser({ loader: loader2, onError }));
    let pReject!: Promise<boolean>;
    act(() => {
      pReject = second.result.current.browse('drv-2', 'Drive 2');
    });
    second.unmount();
    rejectUnmounted(new Error('late error after unmount'));
    expect(await pReject).toBe(false);
    expect(onError).not.toHaveBeenCalled();
  });

  it('clears stale items and breadcrumbs when switching drives and supports error state with retry', async () => {
    const onError = vi.fn();
    const loader = vi
      .fn<CloudTreeNodeLoader<SimpleNode>>()
      .mockResolvedValueOnce({
        currentPath: '/Movies',
        items: [{ id: 'f-1', name: 'Movies', is_dir: true }],
      })
      .mockRejectedValueOnce(new Error('Drive 2 unavailable'))
      .mockResolvedValueOnce({
        currentPath: '/',
        items: [{ id: 'f-2', name: 'Series', is_dir: true }],
      });

    const { result } = renderHook(() => useCloudTreeBrowser({ loader, onError }));

    // retry before any browse is a safe no-op
    await act(async () => {
      expect(await result.current.retry()).toBe(false);
    });

    // whitespace-only rootId is rejected
    await act(async () => {
      expect(await result.current.browse('   ', 'Blank')).toBe(false);
    });
    expect(loader).not.toHaveBeenCalled();

    // Browse drive 1 nested folder directly (seeds root breadcrumb)
    await act(async () => {
      expect(await result.current.browse('drv-1', 'Drive 1', 'f-movies', 'Movies')).toBe(true);
    });
    expect(result.current.breadcrumbs).toEqual([
      { id: 'drv-1', name: 'Drive 1' },
      { id: 'f-movies', name: 'Movies' },
    ]);
    expect(result.current.items).toHaveLength(1);
    expect(result.current.error).toBeNull();

    // Switch to drive 2 which fails -> stale drive 1 items/breadcrumbs are cleared and error is exposed
    await act(async () => {
      expect(await result.current.browse('drv-2', 'Drive 2')).toBe(false);
    });
    expect(result.current.rootId).toBe('drv-2');
    expect(result.current.items).toEqual([]);
    expect(result.current.breadcrumbs).toEqual([]);
    expect(result.current.currentPath).toBe('/');
    expect(result.current.error).toBe('Drive 2 unavailable');
    expect(onError).toHaveBeenCalledTimes(1);

    // Retry re-runs the failed drive 2 browse and clears error on success
    await act(async () => {
      expect(await result.current.retry()).toBe(true);
    });
    expect(result.current.error).toBeNull();
    expect(result.current.items).toEqual([{ id: 'f-2', name: 'Series', is_dir: true }]);
    expect(result.current.breadcrumbs).toEqual([{ id: 'drv-2', name: 'Drive 2' }]);

    // After reset, retry is a no-op
    act(() => {
      result.current.reset();
    });
    expect(result.current.error).toBeNull();
    await act(async () => {
      expect(await result.current.retry()).toBe(false);
    });
  });
});
