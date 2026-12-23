import { describe, expect, it } from 'vitest';
import { addHeaderEntry, removeHeaderEntry, renameHeaderKey } from './headersHelpers';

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
});
