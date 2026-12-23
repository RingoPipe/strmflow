import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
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
});
