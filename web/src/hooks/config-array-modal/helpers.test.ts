import { describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../api/client';
import {
  applyModalSaveToList,
  handleConfigArraySaveError,
  normalizeFieldErrors,
  pruneChangedFieldErrors,
  removeListItemAt,
  validateConfigArrayItem,
} from './helpers';

interface SampleItem {
  id: string;
  name: string;
  url: string;
}

describe('config-array-modal helpers', () => {
  it('normalizes field error maps by dropping empty and undefined entries', () => {
    expect(
      normalizeFieldErrors({
        name: '名称不能为空',
        url: undefined,
        empty: '',
      })
    ).toEqual({ name: '名称不能为空' });
  });

  it('prunes only changed field errors and returns the original reference when nothing changes', () => {
    const emptyErrors = {};
    const prev: SampleItem = { id: '1', name: '', url: '' };
    const nextSame: SampleItem = { id: '1', name: '', url: '' };
    expect(pruneChangedFieldErrors(emptyErrors, prev, nextSame)).toBe(emptyErrors);

    const errors = { name: '名称不能为空', url: '地址无效' };
    expect(pruneChangedFieldErrors(errors, prev, nextSame)).toBe(errors);

    const nextPartial: SampleItem = { id: '1', name: 'Alpha', url: '' };
    expect(pruneChangedFieldErrors(errors, prev, nextPartial)).toEqual({ url: '地址无效' });
  });

  it('validates items with validateFields, validate, and both combined', () => {
    const item: SampleItem = { id: '1', name: '', url: 'https://example.com' };

    expect(
      validateConfigArrayItem(
        item,
        false,
        (candidate) => ({ name: candidate.name ? undefined : '名称不能为空' }),
        () => '表单有误'
      )
    ).toEqual({
      valid: false,
      fieldErrors: { name: '名称不能为空' },
      errorMessage: '表单有误',
    });

    expect(
      validateConfigArrayItem(
        item,
        false,
        (candidate) => ({ name: candidate.name ? undefined : '名称不能为空' }),
        () => null
      )
    ).toEqual({
      valid: false,
      fieldErrors: { name: '名称不能为空' },
      errorMessage: null,
    });

    expect(
      validateConfigArrayItem(
        item,
        true,
        () => ({}),
        () => '全局校验失败'
      )
    ).toEqual({
      valid: false,
      fieldErrors: null,
      errorMessage: '全局校验失败',
    });

    expect(
      validateConfigArrayItem(
        { id: '1', name: 'Alpha', url: 'https://example.com' },
        true,
        () => ({}),
        () => null
      )
    ).toEqual({
      valid: true,
      fieldErrors: null,
      errorMessage: null,
    });
  });

  it('applies create/edit saves and index removals without mutating the source array', () => {
    const items: SampleItem[] = [
      { id: '1', name: 'Alpha', url: 'https://a.test' },
      { id: '2', name: 'Beta', url: 'https://b.test' },
    ];

    const appended = applyModalSaveToList(items, {
      idx: -1,
      item: { id: '3', name: 'Gamma', url: 'https://c.test' },
    });
    expect(appended).toHaveLength(3);
    expect(items).toHaveLength(2);

    const replaced = applyModalSaveToList(items, {
      idx: 0,
      item: { id: '1', name: 'Alpha v2', url: 'https://a.test' },
    });
    expect(replaced[0].name).toBe('Alpha v2');
    expect(items[0].name).toBe('Alpha');

    const removed = removeListItemAt(items, 0);
    expect(removed).toEqual([{ id: '2', name: 'Beta', url: 'https://b.test' }]);
    expect(items).toHaveLength(2);

    const outOfBounds = applyModalSaveToList(items, {
      idx: 5,
      item: { id: '4', name: 'Delta', url: 'https://d.test' },
    });
    expect(outOfBounds).toHaveLength(3);
    expect(outOfBounds[2].name).toBe('Delta');
  });

  it('handles abort, unauthorized, callback-reported, and rethrown save errors', () => {
    const onError = vi.fn();

    const abortErr = new Error('aborted');
    abortErr.name = 'AbortError';
    expect(handleConfigArraySaveError(abortErr, onError)).toBe(false);
    expect(onError).not.toHaveBeenCalled();

    const unauthorizedErr = new ApiError('Unauthorized', 401);
    expect(handleConfigArraySaveError(unauthorizedErr, onError)).toBe(false);
    expect(onError).not.toHaveBeenCalled();

    const serverErr = new Error('Save failed');
    expect(handleConfigArraySaveError(serverErr, onError)).toBe(false);
    expect(onError).toHaveBeenCalledWith('Save failed');

    expect(() => handleConfigArraySaveError(serverErr)).toThrow('Save failed');
  });
});
