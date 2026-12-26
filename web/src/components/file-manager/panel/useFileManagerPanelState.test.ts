import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import * as fileManagerApi from '../../../api/filemanager';
import { setAppDomainsStateForTest } from '../../../stores/appDomainsStore';
import { getToasts, resetToastStore } from '../../../stores/toastStore';
import { installFetchRouter, makeDrive, makeMedium, makeTask } from '../../../test/fixtures';
import { resolveDefaultPaneMediumIds, useFileManagerPanelState } from './useFileManagerPanelState';

describe('resolveDefaultPaneMediumIds', () => {
  it('returns empty ids when media list is empty', () => {
    expect(resolveDefaultPaneMediumIds([])).toEqual({ leftId: '', rightId: '' });
  });

  it('prefers gdrive for left pane and local for right pane', () => {
    const local = makeMedium({ id: 'local:/media', medium: 'local' });
    const gdrive = makeMedium({ id: 'gdrive:drv-1', medium: 'gdrive' });
    expect(resolveDefaultPaneMediumIds([local, gdrive])).toEqual({
      leftId: 'gdrive:drv-1',
      rightId: 'local:/media',
    });
  });

  it('falls back to positional media when gdrive or local is absent', () => {
    const first = makeMedium({ id: 'gdrive:drv-1', medium: 'gdrive' });
    const second = makeMedium({ id: 'gdrive:drv-2', medium: 'gdrive' });
    expect(resolveDefaultPaneMediumIds([first, second])).toEqual({
      leftId: 'gdrive:drv-1',
      rightId: 'gdrive:drv-2',
    });
    expect(resolveDefaultPaneMediumIds([first])).toEqual({
      leftId: 'gdrive:drv-1',
      rightId: 'gdrive:drv-1',
    });
  });
});

describe('useFileManagerPanelState', () => {
  it('loads media, switches pane modes, and surfaces errors via toast', async () => {
    const local = makeMedium({ id: 'local:/strm', medium: 'local' });
    let shouldFail = false;

    installFetchRouter({
      'GET /api/fm/media': () => {
        if (shouldFail) {
          return new Response(JSON.stringify({ message: 'media offline' }), {
            status: 500,
            headers: { 'Content-Type': 'application/json' },
          });
        }
        return [local];
      },
    });

    setAppDomainsStateForTest({ tasks: [makeTask()], drives: [makeDrive()] });
    resetToastStore();

    const { result } = renderHook(() => useFileManagerPanelState());

    await waitFor(() => {
      expect(result.current.loadingMedia).toBe(false);
    });
    expect(result.current.media).toHaveLength(1);
    expect(result.current.defaultLeftId).toBe('local:/strm');
    expect(result.current.defaultRightId).toBe('local:/strm');

    act(() => {
      result.current.handleSelectDualPane();
      result.current.handleActivateRightPane();
    });
    expect(result.current.dualPane).toBe(true);
    expect(result.current.activePaneId).toBe('right');

    act(() => {
      result.current.handleSelectSinglePane();
    });
    expect(result.current.dualPane).toBe(false);
    expect(result.current.activePaneId).toBe('left');

    act(() => {
      result.current.handleOpenAddRoot();
      result.current.triggerReloadBoth();
    });
    expect(result.current.showAddRoot).toBe(true);
    expect(result.current.reloadSignal).toBe(1);

    act(() => {
      result.current.handleCloseAddRoot();
    });
    expect(result.current.showAddRoot).toBe(false);

    shouldFail = true;
    act(() => {
      result.current.handleRefreshMedia();
    });

    await waitFor(() => {
      expect(result.current.loadingMedia).toBe(false);
    });
    expect(getToasts()).toEqual(
      expect.arrayContaining([
        expect.objectContaining({
          type: 'error',
          text: expect.stringContaining('media offline'),
        }),
      ])
    );
    resetToastStore();
  });

  it('clears rightLoc and dragPayload when returning to single pane and ignores superseded media errors', async () => {
    const local = makeMedium({ id: 'local:/strm', medium: 'local' });
    let rejectFirst!: (reason: unknown) => void;
    let callCount = 0;

    vi.spyOn(fileManagerApi.fileManagerApi, 'fmListMedia').mockImplementation(() => {
      callCount += 1;
      if (callCount === 1) {
        return new Promise((_resolve, reject) => {
          rejectFirst = reject;
        });
      }
      return Promise.resolve([local]);
    });

    setAppDomainsStateForTest({ tasks: [makeTask()], drives: [makeDrive()] });
    resetToastStore();

    try {
      const { result } = renderHook(() => useFileManagerPanelState());

      // Trigger a second media load before the first settles
      act(() => {
        result.current.handleRefreshMedia();
      });

      await waitFor(() => {
        expect(result.current.media).toHaveLength(1);
      });

      // Late rejection of the superseded first load must not emit an error toast
      await act(async () => {
        rejectFirst(new Error('stale network failure'));
        await Promise.resolve();
      });
      expect(getToasts()).toHaveLength(0);

      // Populate rightLoc and dragPayload in dual-pane mode, then switch back to single pane
      act(() => {
        result.current.handleSelectDualPane();
        result.current.setRightLoc({
          mediumId: 'local:/strm',
          medium: 'local',
          driveId: '',
          path: '/strm',
          folderId: '/strm',
          readOnly: false,
        });
        result.current.setDragPayload({
          srcPaneId: 'right',
          srcMedium: 'local',
          srcDriveId: '',
          srcPath: '/strm',
          srcReadOnly: false,
          items: [{ id: '1', name: 'a.mkv', path: '/strm/a.mkv', is_dir: false }],
        });
      });
      expect(result.current.rightLoc).not.toBeNull();
      expect(result.current.dragPayload).not.toBeNull();

      act(() => {
        result.current.handleSelectSinglePane();
      });
      expect(result.current.dualPane).toBe(false);
      expect(result.current.rightLoc).toBeNull();
      expect(result.current.dragPayload).toBeNull();
    } finally {
      vi.restoreAllMocks();
      resetToastStore();
    }
  });
});
