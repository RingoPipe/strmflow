import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../../api/filemanager';
import { getToasts } from '../../../stores/toastStore';
import { makeFmEntry } from '../../../test/fixtures';
import type { FmBatchRenamePreviewRow, FmOpResult } from '../../../types/filemanager';
import { useBatchRename } from './useBatchRename';

function makePreviewRow(overrides: Partial<FmBatchRenamePreviewRow> = {}): FmBatchRenamePreviewRow {
  return {
    id: 'file-1',
    old_name: 'ep01.mkv',
    new_name: 'Show S01E01.mkv',
    changed: true,
    conflict: null,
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
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('useBatchRename', () => {
  it('debounces preview requests and maps episode, replace, affix, and sequence rule payloads', async () => {
    vi.useFakeTimers();
    const previewSpy = vi
      .spyOn(fileManagerApi, 'fmBatchRenamePreview')
      .mockResolvedValue([makePreviewRow()]);
    const items = [
      makeFmEntry({
        id: 'file-1',
        name: 'ep01.mkv',
        parent_id: '/data/shows',
        is_dir: false,
      }),
    ];

    const { result } = renderHook(() =>
      useBatchRename({
        medium: 'local',
        driveId: '',
        items,
        onClose: vi.fn(),
        onDone: vi.fn(),
      })
    );

    // Not called before 180ms debounce expires
    expect(previewSpy).not.toHaveBeenCalled();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });

    expect(previewSpy).toHaveBeenCalledTimes(1);
    expect(previewSpy).toHaveBeenLastCalledWith(
      {
        medium: 'local',
        drive_id: '',
        items: [{ id: 'file-1', name: 'ep01.mkv', is_dir: false, parent_id: '/data/shows' }],
        rule: expect.objectContaining({
          mode: 'episode',
          season: 1,
          ep_offset: 0,
          ep_pad: 2,
          keep_tags: true,
          template: '{title} S{season}E{ep}{tags}{ext}',
        }),
      },
      { signal: expect.any(AbortSignal) }
    );
    expect(result.current.rows).toHaveLength(1);
    expect(result.current.changedCount).toBe(1);
    expect(result.current.conflictCount).toBe(0);

    // Rapid updates coalesce into a single debounced preview call (replace + regex mode)
    act(() => {
      result.current.setRuleField('mode', 'replace');
      result.current.setRuleField('find', '\\[.*\\]');
      result.current.setRuleField('replace', '');
      result.current.setRuleField('useRegex', true);
      result.current.setRuleField('caseSensitive', true);
      result.current.setRuleField('includeExt', true);
    });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(100);
    });
    expect(previewSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(80);
    });
    expect(previewSpy).toHaveBeenCalledTimes(2);
    expect(previewSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        rule: expect.objectContaining({
          mode: 'replace',
          find: '\\[.*\\]',
          replace: '',
          use_regex: true,
          case_sensitive: true,
          include_ext: true,
        }),
      }),
      { signal: expect.any(AbortSignal) }
    );

    // Affix mode (prefix, suffix, trimStart, trimEnd)
    act(() => {
      result.current.setRuleField('mode', 'affix');
      result.current.setRuleField('prefix', 'PRE_');
      result.current.setRuleField('suffix', '_SUF');
      result.current.setRuleField('trimStart', 2);
      result.current.setRuleField('trimEnd', 3);
    });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });
    expect(previewSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        rule: expect.objectContaining({
          mode: 'affix',
          prefix: 'PRE_',
          suffix: '_SUF',
          trim_start: 2,
          trim_end: 3,
        }),
      }),
      { signal: expect.any(AbortSignal) }
    );

    // Sequence mode clamps step >= 1, maps blank season to null, and uses seqTpl
    act(() => {
      result.current.setRuleField('mode', 'sequence');
      result.current.setRuleField('season', '   ');
      result.current.setRuleField('startNum', 10);
      result.current.setRuleField('step', 0);
      result.current.setRuleField('seqTpl', '{title}-{num}{ext}');
    });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });
    expect(previewSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        rule: expect.objectContaining({
          mode: 'sequence',
          season: null,
          start_num: 10,
          step: 1,
          template: '{title}-{num}{ext}',
        }),
      }),
      { signal: expect.any(AbortSignal) }
    );
  });

  it('captures preview errors and blocks execution when conflicts exist or nothing changed', async () => {
    vi.useFakeTimers();
    const previewSpy = vi
      .spyOn(fileManagerApi, 'fmBatchRenamePreview')
      .mockRejectedValueOnce(new Error('无效正则表达式'))
      .mockResolvedValueOnce([makePreviewRow({ id: 'f1', conflict: '重名冲突', changed: true })])
      .mockResolvedValueOnce([
        makePreviewRow({ id: 'f1', old_name: 'a.mkv', new_name: 'a.mkv', changed: false }),
      ]);
    const executeSpy = vi.spyOn(fileManagerApi, 'fmBatchRenameExecute');
    const items = [makeFmEntry({ id: 'f1', name: 'a.mkv' })];

    const { result } = renderHook(() =>
      useBatchRename({
        medium: 'gdrive',
        driveId: 'drv-1',
        items,
        onClose: vi.fn(),
        onDone: vi.fn(),
      })
    );

    // 1. Preview fails
    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });
    expect(result.current.previewErr).toBe('无效正则表达式');
    expect(result.current.loading).toBe(false);

    // 2. Preview returns conflict -> handleExecute is a no-op
    act(() => {
      result.current.setRuleField('title', 'Test');
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });
    expect(result.current.previewErr).toBe('');
    expect(result.current.conflictCount).toBe(1);

    await act(async () => {
      await result.current.handleExecute();
    });
    expect(executeSpy).not.toHaveBeenCalled();

    // 3. Preview returns unchanged rows -> handleExecute is a no-op
    act(() => {
      result.current.setRuleField('title', 'Test 2');
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });
    expect(result.current.conflictCount).toBe(0);
    expect(result.current.changedCount).toBe(0);

    await act(async () => {
      await result.current.handleExecute();
    });
    expect(executeSpy).not.toHaveBeenCalled();
    expect(previewSpy).toHaveBeenCalledTimes(3);
  });

  it('handles execution success, partial failure, and rejection cleanly', async () => {
    vi.useFakeTimers();
    const rows = [
      makePreviewRow({ id: 'f1' }),
      makePreviewRow({ id: 'f2', old_name: 'ep02.mkv', new_name: 'Show S01E02.mkv' }),
    ];
    vi.spyOn(fileManagerApi, 'fmBatchRenamePreview').mockResolvedValue(rows);
    const executeSpy = vi
      .spyOn(fileManagerApi, 'fmBatchRenameExecute')
      .mockResolvedValueOnce(makeOpResult({ succeeded: 2, failed: 0 }))
      .mockResolvedValueOnce(makeOpResult({ succeeded: 1, failed: 1, errors: ['权限不足'] }))
      .mockRejectedValueOnce(new Error('网络断开'));

    const onClose = vi.fn();
    const onDone = vi.fn();
    const items = [makeFmEntry({ id: 'f1' }), makeFmEntry({ id: 'f2' })];

    const { result } = renderHook(() =>
      useBatchRename({
        medium: 'gdrive',
        driveId: 'drv-1',
        items,
        onClose,
        onDone,
      })
    );

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });

    // 1. Full success
    await act(async () => {
      await result.current.handleExecute();
    });
    expect(executeSpy).toHaveBeenCalledWith({
      medium: 'gdrive',
      drive_id: 'drv-1',
      items: rows,
    });
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'success', text: '已批量重命名 2 个项目' })
    );
    expect(onDone).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(result.current.executing).toBe(false);

    // 2. Partial failure
    await act(async () => {
      await result.current.handleExecute();
    });
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'error', text: '重命名完成：成功 1，失败 1（权限不足）' })
    );
    expect(onDone).toHaveBeenCalledTimes(2);
    expect(onClose).toHaveBeenCalledTimes(2);

    // 3. Thrown error -> does not invoke onDone or onClose
    await act(async () => {
      await result.current.handleExecute();
    });
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'error', text: '网络断开' })
    );
    expect(onDone).toHaveBeenCalledTimes(2);
    expect(onClose).toHaveBeenCalledTimes(2);
    expect(result.current.executing).toBe(false);
  });

  it('ignores stale preview responses after unmount', async () => {
    vi.useFakeTimers();
    let resolvePreview!: (rows: FmBatchRenamePreviewRow[]) => void;
    vi.spyOn(fileManagerApi, 'fmBatchRenamePreview').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolvePreview = resolve;
        })
    );
    const items = [makeFmEntry({ id: 'f1' })];

    const { unmount } = renderHook(() =>
      useBatchRename({
        medium: 'local',
        driveId: '',
        items,
        onClose: vi.fn(),
        onDone: vi.fn(),
      })
    );

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });
    unmount();

    // Resolving after unmount should not throw or trigger warnings
    await act(async () => {
      resolvePreview([makePreviewRow()]);
      await Promise.resolve();
    });
  });

  it('marks loading immediately during debounce and blocks handleExecute while loading, errored, or executing', async () => {
    vi.useFakeTimers();
    const initialRow = makePreviewRow({
      id: 'f1',
      old_name: 'ep01.mkv',
      new_name: 'Initial S01E01.mkv',
    });
    const updatedRow = makePreviewRow({
      id: 'f1',
      old_name: 'ep01.mkv',
      new_name: 'Updated S01E01.mkv',
    });
    const previewSpy = vi
      .spyOn(fileManagerApi, 'fmBatchRenamePreview')
      .mockResolvedValueOnce([initialRow])
      .mockResolvedValueOnce([updatedRow])
      .mockRejectedValueOnce(new Error('规则语法错误'))
      .mockResolvedValueOnce([updatedRow]);

    let resolveExec!: (res: FmOpResult) => void;
    const executeSpy = vi.spyOn(fileManagerApi, 'fmBatchRenameExecute').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveExec = resolve;
        })
    );

    const initialItems = [makeFmEntry({ id: 'f1', name: 'ep01.mkv' })];
    const nextItems = [makeFmEntry({ id: 'f1', name: 'ep01.mkv' })];

    const { result, rerender } = renderHook(
      ({ items, driveId }: { items: ReturnType<typeof makeFmEntry>[]; driveId: string }) =>
        useBatchRename({
          medium: 'gdrive',
          driveId,
          items,
          onClose: vi.fn(),
          onDone: vi.fn(),
        }),
      { initialProps: { items: initialItems, driveId: 'drv-1' } }
    );

    // Loading is true immediately on mount during the 180ms debounce window
    expect(result.current.loading).toBe(true);
    expect(previewSpy).not.toHaveBeenCalled();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });
    expect(result.current.loading).toBe(false);
    expect(result.current.rows).toEqual([initialRow]);

    // Rule edit immediately marks loading=true while keeping prior rows visible, and blocks handleExecute
    act(() => {
      result.current.setRuleField('title', 'Updated');
    });
    expect(result.current.loading).toBe(true);
    expect(result.current.rows).toEqual([initialRow]);

    await act(async () => {
      await result.current.handleExecute();
    });
    expect(executeSpy).not.toHaveBeenCalled();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });
    expect(result.current.loading).toBe(false);
    expect(result.current.rows).toEqual([updatedRow]);

    // Prop change immediately marks loading=true and blocks handleExecute during debounce
    rerender({ items: nextItems, driveId: 'drv-2' });
    expect(result.current.loading).toBe(true);

    await act(async () => {
      await result.current.handleExecute();
    });
    expect(executeSpy).not.toHaveBeenCalled();

    // Preview error keeps stale rows blocked from execution
    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });
    expect(result.current.loading).toBe(false);
    expect(result.current.previewErr).toBe('规则语法错误');
    expect(result.current.changedCount).toBe(1);

    await act(async () => {
      await result.current.handleExecute();
    });
    expect(executeSpy).not.toHaveBeenCalled();

    // Next rule edit clears previewErr immediately and sets loading=true
    act(() => {
      result.current.setRuleField('title', 'Valid');
    });
    expect(result.current.previewErr).toBe('');
    expect(result.current.loading).toBe(true);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });
    expect(result.current.loading).toBe(false);

    // Re-entrant handleExecute while already executing is ignored
    let execPromise!: Promise<void>;
    act(() => {
      execPromise = result.current.handleExecute();
    });
    expect(result.current.executing).toBe(true);
    expect(executeSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      await result.current.handleExecute();
    });
    expect(executeSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolveExec(makeOpResult({ succeeded: 1, failed: 0 }));
      await execPromise;
    });
    expect(result.current.executing).toBe(false);
  });

  it('sends season: null in template mode unless fieldOverrides.season is set and sanitizes numeric fields', async () => {
    vi.useFakeTimers();
    const previewSpy = vi
      .spyOn(fileManagerApi, 'fmBatchRenamePreview')
      .mockResolvedValue([makePreviewRow()]);
    const items = [makeFmEntry({ id: 'f1', name: 'Show S02E05.mkv' })];

    const { result } = renderHook(() =>
      useBatchRename({
        medium: 'local',
        driveId: '',
        items,
        onClose: vi.fn(),
        onDone: vi.fn(),
      })
    );

    act(() => {
      result.current.setRuleField('mode', 'template');
      result.current.setRuleField('trimStart', -3.7);
      result.current.setRuleField('trimEnd', 2.9);
      result.current.setRuleField('epOffset', -2.8);
      result.current.setRuleField('epPad', 0);
      result.current.setRuleField('startNum', 0);
      result.current.setRuleField('step', -5);
    });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });

    expect(previewSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        rule: expect.objectContaining({
          mode: 'template',
          season: null,
          trim_start: 0,
          trim_end: 2,
          ep_offset: -2,
          ep_pad: 1,
          start_num: 0,
          step: 1,
        }),
      }),
      { signal: expect.any(AbortSignal) }
    );

    act(() => {
      result.current.setRuleField('fieldOverrides', { season: 'S03' });
    });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });

    expect(previewSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        rule: expect.objectContaining({
          mode: 'template',
          season: 3,
          field_overrides: { season: 'S03' },
        }),
      }),
      { signal: expect.any(AbortSignal) }
    );
  });

  it('tracks isDirty against default rule fields, overrides, and template tokens', () => {
    vi.useFakeTimers();
    vi.spyOn(fileManagerApi, 'fmBatchRenamePreview').mockResolvedValue([]);
    const items = [makeFmEntry({ id: 'f1', name: 'ep01.mkv' })];

    const { result } = renderHook(() =>
      useBatchRename({
        medium: 'local',
        driveId: '',
        items,
        onClose: vi.fn(),
        onDone: vi.fn(),
      })
    );

    expect(result.current.isDirty).toBe(false);

    act(() => {
      result.current.setRuleField('title', 'Frieren');
    });
    expect(result.current.isDirty).toBe(true);

    act(() => {
      result.current.setRuleField('title', '');
    });
    expect(result.current.isDirty).toBe(false);

    act(() => {
      result.current.setRuleField('fieldOverrides', { year: '2025' });
    });
    expect(result.current.isDirty).toBe(true);

    act(() => {
      result.current.setRuleField('fieldOverrides', { year: '' });
    });
    expect(result.current.isDirty).toBe(false);

    act(() => {
      result.current.setRuleField('templateTokens', [{ kind: 'text', value: 'Custom' }]);
    });
    expect(result.current.isDirty).toBe(true);
  });

  it('aborts in-flight preview requests when rules change across debounce windows or on unmount', async () => {
    vi.useFakeTimers();
    const signals: Array<AbortSignal | undefined> = [];
    let rejectFirst!: (err: unknown) => void;
    let resolveSecond!: (rows: FmBatchRenamePreviewRow[]) => void;

    vi.spyOn(fileManagerApi, 'fmBatchRenamePreview')
      .mockImplementationOnce((_payload, opts) => {
        signals.push(opts?.signal);
        return new Promise<FmBatchRenamePreviewRow[]>((_resolve, reject) => {
          rejectFirst = reject;
        });
      })
      .mockImplementationOnce((_payload, opts) => {
        signals.push(opts?.signal);
        return new Promise<FmBatchRenamePreviewRow[]>((resolve) => {
          resolveSecond = resolve;
        });
      });

    const items = [makeFmEntry({ id: 'f1', name: 'ep01.mkv' })];
    const { result, unmount } = renderHook(() =>
      useBatchRename({
        medium: 'local',
        driveId: '',
        items,
        onClose: vi.fn(),
        onDone: vi.fn(),
      })
    );

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });
    expect(signals[0]?.aborted).toBe(false);

    act(() => {
      result.current.setRuleField('title', 'NextShow');
    });
    expect(signals[0]?.aborted).toBe(true);

    const abortErr = new Error('The operation was aborted.');
    abortErr.name = 'AbortError';
    await act(async () => {
      rejectFirst(abortErr);
      await Promise.resolve();
    });
    expect(result.current.previewErr).toBe('');

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });
    expect(signals[1]?.aborted).toBe(false);

    const latestRow = makePreviewRow({ new_name: 'NextShow S01E01.mkv' });
    await act(async () => {
      resolveSecond([latestRow]);
      await Promise.resolve();
    });
    expect(result.current.rows).toEqual([latestRow]);
    expect(result.current.previewErr).toBe('');

    unmount();
    expect(signals[1]?.aborted).toBe(true);
  });

  it('formats partial failure toast without parenthetical details when errors array is empty', async () => {
    vi.useFakeTimers();
    const rows = [makePreviewRow({ id: 'f1' })];
    vi.spyOn(fileManagerApi, 'fmBatchRenamePreview').mockResolvedValue(rows);
    vi.spyOn(fileManagerApi, 'fmBatchRenameExecute').mockResolvedValueOnce(
      makeOpResult({ succeeded: 1, failed: 1, errors: [] })
    );

    const onClose = vi.fn();
    const onDone = vi.fn();
    const items = [makeFmEntry({ id: 'f1' })];
    const { result } = renderHook(() =>
      useBatchRename({
        medium: 'local',
        driveId: '',
        items,
        onClose,
        onDone,
      })
    );

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });

    await act(async () => {
      await result.current.handleExecute();
    });

    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'error', text: '重命名完成：成功 1，失败 1' })
    );
    expect(onDone).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
