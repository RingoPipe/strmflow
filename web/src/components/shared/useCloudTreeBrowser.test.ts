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
  });
});
