import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { useConfigArrayModal } from './useConfigArrayModal';

interface SampleItem {
  id: string;
  name: string;
}

describe('useConfigArrayModal', () => {
  it('creates, validates, updates, and removes items in a config array', async () => {
    const onSaveList = vi.fn(async () => {});
    const onSuccess = vi.fn();
    const onError = vi.fn();

    const initial: SampleItem[] = [{ id: '1', name: 'Alpha' }];

    const { result, rerender } = renderHook(
      ({ items }) =>
        useConfigArrayModal<SampleItem>({
          items,
          onSaveList,
          validate: (item) => (!item.name.trim() ? '名称不能为空' : null),
          onSuccess,
          onError,
          successMessage: '已保存',
        }),
      { initialProps: { items: initial } }
    );

    // Open create with invalid empty name -> validation blocks save
    act(() => {
      result.current.openCreate({ id: '2', name: '' });
    });
    expect(result.current.isEditing).toBe(false);

    let saved = true;
    await act(async () => {
      saved = await result.current.save();
    });
    expect(saved).toBe(false);
    expect(onError).toHaveBeenCalledWith('名称不能为空');
    expect(onSaveList).not.toHaveBeenCalled();

    // Patch item and save -> appends to list and closes modal
    act(() => {
      result.current.updateItem({ name: 'Beta' });
    });
    await act(async () => {
      saved = await result.current.save();
    });
    expect(saved).toBe(true);
    expect(onSaveList).toHaveBeenCalledWith([
      { id: '1', name: 'Alpha' },
      { id: '2', name: 'Beta' },
    ]);
    expect(onSuccess).toHaveBeenCalledWith('已保存');
    expect(result.current.editing).toBeNull();

    // Edit existing item at index 0
    const nextItems: SampleItem[] = [
      { id: '1', name: 'Alpha' },
      { id: '2', name: 'Beta' },
    ];
    rerender({ items: nextItems });
    act(() => {
      result.current.openEdit(0, { ...nextItems[0] });
    });
    expect(result.current.isEditing).toBe(true);
    act(() => {
      result.current.updateItem((prev) => ({ ...prev, name: 'Alpha Updated' }));
    });
    await act(async () => {
      saved = await result.current.save();
    });
    expect(saved).toBe(true);
    expect(onSaveList).toHaveBeenLastCalledWith([
      { id: '1', name: 'Alpha Updated' },
      { id: '2', name: 'Beta' },
    ]);

    // Remove item at index 1
    await act(async () => {
      await result.current.removeAt(1);
    });
    expect(onSaveList).toHaveBeenLastCalledWith([{ id: '1', name: 'Alpha' }]);
  });

  it('tracks isDirty baseline, locks concurrent saves, blocks close while saving, and clears fieldErrors on change', async () => {
    let resolveSave!: () => void;
    const onSaveList = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveSave = resolve;
        })
    );

    const { result } = renderHook(() =>
      useConfigArrayModal<SampleItem>({
        items: [{ id: '1', name: 'Alpha' }],
        onSaveList,
        validateFields: (item) => ({
          name: !item.name.trim() ? '名称不能为空' : undefined,
        }),
      })
    );

    act(() => {
      result.current.openCreate({ id: '2', name: '' });
    });
    expect(result.current.isDirty).toBe(false);
    expect(result.current.fieldErrors).toEqual({});

    // Validation sets fieldErrors without calling onSaveList
    let saved = true;
    await act(async () => {
      saved = await result.current.save();
    });
    expect(saved).toBe(false);
    expect(result.current.fieldErrors).toEqual({ name: '名称不能为空' });
    expect(onSaveList).not.toHaveBeenCalled();

    // Editing field clears its error and marks dirty
    act(() => {
      result.current.updateItem({ name: 'Beta' });
    });
    expect(result.current.fieldErrors).toEqual({});
    expect(result.current.isDirty).toBe(true);

    // Reverting to baseline clears dirty
    act(() => {
      result.current.updateItem({ name: '' });
    });
    expect(result.current.isDirty).toBe(false);

    act(() => {
      result.current.updateItem({ name: 'Beta' });
    });

    // Double-click save fires only one request and blocks close while in flight
    let firstSave!: Promise<boolean>;
    let secondSave!: Promise<boolean>;
    act(() => {
      firstSave = result.current.save();
      secondSave = result.current.save();
    });

    expect(result.current.saving).toBe(true);
    expect(onSaveList).toHaveBeenCalledTimes(1);

    // close() is ignored while saving
    act(() => {
      result.current.close();
    });
    expect(result.current.editing).not.toBeNull();

    await act(async () => {
      resolveSave();
      const [r1, r2] = await Promise.all([firstSave, secondSave]);
      expect(r1).toBe(true);
      expect(r2).toBe(false);
    });

    expect(result.current.saving).toBe(false);
    expect(result.current.editing).toBeNull();
    expect(result.current.isDirty).toBe(false);
  });

  it('handles setEditing(null), idx switching, clearFieldError, idle updateItem/save, and save/removeAt errors', async () => {
    const onSaveList = vi.fn(async () => {
      throw new Error('save boom');
    });
    const onError = vi.fn();

    const { result } = renderHook(() =>
      useConfigArrayModal<SampleItem>({
        items: [{ id: '1', name: 'Alpha' }],
        onSaveList,
        validateFields: (item) => ({
          name: !item.name.trim() ? '名称不能为空' : undefined,
        }),
        onError,
      })
    );

    // Calling save or updateItem when modal is closed is a safe no-op
    act(() => {
      result.current.updateItem({ name: 'Ignored' });
    });
    expect(result.current.editing).toBeNull();
    expect(await result.current.save()).toBe(false);

    // Open via setEditing directly and verify clearFieldError no-op and removal
    act(() => {
      result.current.setEditing({ idx: -1, item: { id: '2', name: '' } });
    });
    expect(result.current.isDirty).toBe(false);

    await act(async () => {
      await result.current.save();
    });
    expect(result.current.fieldErrors).toEqual({ name: '名称不能为空' });

    act(() => {
      result.current.clearFieldError('nonexistent');
    });
    expect(result.current.fieldErrors).toEqual({ name: '名称不能为空' });

    act(() => {
      result.current.clearFieldError('name');
    });
    expect(result.current.fieldErrors).toEqual({});

    // Switching idx via setEditing resets baseline and clears fieldErrors
    await act(async () => {
      await result.current.save();
    });
    expect(result.current.fieldErrors).toEqual({ name: '名称不能为空' });
    act(() => {
      result.current.setEditing({ idx: 0, item: { id: '1', name: 'Alpha' } });
    });
    expect(result.current.fieldErrors).toEqual({});
    expect(result.current.isDirty).toBe(false);

    // Failed save invokes onError and preserves editing state
    let saveOk = true;
    await act(async () => {
      saveOk = await result.current.save();
    });
    expect(saveOk).toBe(false);
    expect(onError).toHaveBeenCalledWith('save boom');
    expect(result.current.saving).toBe(false);
    expect(result.current.editing).not.toBeNull();

    // setEditing(null) closes modal when idle
    act(() => {
      result.current.setEditing(null);
    });
    expect(result.current.editing).toBeNull();

    // Failed removeAt invokes onError and returns false
    let removeOk = true;
    await act(async () => {
      removeOk = await result.current.removeAt(0);
    });
    expect(removeOk).toBe(false);
    expect(onError).toHaveBeenCalledTimes(2);
  });

  it('ignores setEditing(null) while a save request is in flight', async () => {
    let resolveSave!: () => void;
    const onSaveList = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveSave = resolve;
        })
    );

    const { result } = renderHook(() =>
      useConfigArrayModal<SampleItem>({
        items: [{ id: '1', name: 'Alpha' }],
        onSaveList,
      })
    );

    act(() => {
      result.current.openCreate({ id: '2', name: 'Beta' });
    });

    let pending!: Promise<boolean>;
    act(() => {
      pending = result.current.save();
    });
    expect(result.current.saving).toBe(true);

    act(() => {
      result.current.setEditing(null);
    });
    expect(result.current.editing).not.toBeNull();

    await act(async () => {
      resolveSave();
      expect(await pending).toBe(true);
    });
    expect(result.current.editing).toBeNull();
  });

  it('skips post-unmount callbacks when save or removeAt settles after unmount', async () => {
    let resolveSave!: () => void;
    let rejectRemove!: (err: Error) => void;
    const onSaveList = vi
      .fn()
      .mockImplementationOnce(
        () =>
          new Promise<void>((resolve) => {
            resolveSave = resolve;
          })
      )
      .mockImplementationOnce(
        () =>
          new Promise<void>((_resolve, reject) => {
            rejectRemove = reject;
          })
      );
    const onSuccess = vi.fn();
    const onError = vi.fn();

    const { result, unmount } = renderHook(() =>
      useConfigArrayModal<SampleItem>({
        items: [{ id: '1', name: 'Alpha' }],
        onSaveList,
        onSuccess,
        onError,
        successMessage: '已保存',
      })
    );

    act(() => {
      result.current.openCreate({ id: '2', name: 'Beta' });
    });

    let savePromise!: Promise<boolean>;
    let removePromise!: Promise<boolean>;
    act(() => {
      savePromise = result.current.save();
      removePromise = result.current.removeAt(0);
    });

    unmount();

    await act(async () => {
      resolveSave();
      rejectRemove(new Error('late remove error'));
      expect(await savePromise).toBe(true);
      expect(await removePromise).toBe(false);
    });

    expect(onSuccess).not.toHaveBeenCalled();
    expect(onError).not.toHaveBeenCalled();
  });
});
