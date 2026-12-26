import { describe, expect, it } from 'vitest';
import {
  addHeaderEntry,
  removeHeaderEntry,
  renameHeaderKey,
  setHeaderValue,
  tryRenameHeaderKey,
} from './headersHelpers';

describe('headersHelpers', () => {
  it('renames a header key in place while preserving key order', () => {
    const next = renameHeaderKey(
      { Authorization: 'Bearer tok', 'X-Old': '1', 'X-Last': '2' },
      'X-Old',
      'X-New',
      '1'
    );
    expect(Object.keys(next)).toEqual(['Authorization', 'X-New', 'X-Last']);
    expect(next['X-New']).toBe('1');
  });

  it('generates a unique header key when sequential default collides', () => {
    const next = addHeaderEntry({
      Authorization: 'Bearer tok',
      'X-Header-3': 'existing',
    });
    expect(next).toEqual({
      Authorization: 'Bearer tok',
      'X-Header-3': 'existing',
      'X-Header-4': '',
    });
  });

  it('removes a header entry immutably', () => {
    const original = { Authorization: 'Bearer tok', 'X-Trace': 'abc' };
    const next = removeHeaderEntry(original, 'Authorization');
    expect(next).toEqual({ 'X-Trace': 'abc' });
    expect(original).toEqual({ Authorization: 'Bearer tok', 'X-Trace': 'abc' });
  });

  it('handles empty objects, multi-key collisions, missing keys, and nullish inputs safely', () => {
    expect(addHeaderEntry({})).toEqual({ 'X-Header-1': '' });
    expect(
      addHeaderEntry({
        'X-Header-1': 'a',
        'X-Header-2': 'b',
        'X-Header-3': 'c',
      })
    ).toEqual({
      'X-Header-1': 'a',
      'X-Header-2': 'b',
      'X-Header-3': 'c',
      'X-Header-4': '',
    });

    // Renaming a missing key leaves entries unchanged
    expect(renameHeaderKey({ A: '1' }, 'Missing', 'B', '2')).toEqual({ A: '1' });

    // Updating value with identical key preserves order
    expect(renameHeaderKey({ A: '1', B: '2' }, 'A', 'A', 'updated')).toEqual({
      A: 'updated',
      B: '2',
    });

    // Removing a missing key returns a new shallow copy
    const src = { A: '1' };
    const afterMissingRemove = removeHeaderEntry(src, 'Missing');
    expect(afterMissingRemove).toEqual({ A: '1' });
    expect(afterMissingRemove).not.toBe(src);

    // Defensive runtime nullish fallbacks
    const nullish = undefined as unknown as Record<string, string>;
    expect(renameHeaderKey(nullish, 'A', 'B', '1')).toEqual({});
    expect(addHeaderEntry(nullish)).toEqual({ 'X-Header-1': '' });
    expect(removeHeaderEntry(nullish, 'A')).toEqual({});
  });

  it('prevents silent overwrite on duplicate key rename and safely handles prototype keys', () => {
    const initial = { Authorization: 'Bearer tok', 'X-Custom': 'val' };
    const collided = tryRenameHeaderKey(initial, 'X-Custom', 'Authorization', 'val');
    expect(collided.collision).toBe(true);
    expect(collided.headers).toBe(initial);

    const updated = setHeaderValue(initial, '__proto__', 'safe-val');
    expect(Object.getPrototypeOf(updated)).toBe(Object.prototype);
    expect(Object.prototype.hasOwnProperty.call(updated, '__proto__')).toBe(true);
    expect(updated['__proto__']).toBe('safe-val');
  });
});
