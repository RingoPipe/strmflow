import { describe, expect, it } from 'vitest';
import type { FmRenameTemplateToken } from '../../../../types/filemanager';
import {
  FIELD_META_MAP,
  createFieldTokenFromMeta,
  getActiveOverridableFields,
  hasAnyFieldOverride,
  hasEpisodeOrIndexField,
  insertTokenBeforeExt,
  moveTokenAt,
  parseDraggedTokenIndex,
  removeTokenAt,
  updateTokenAt,
  visualizeSpaces,
} from './renameTemplateBuilderHelpers';

describe('renameTemplateBuilderHelpers', () => {
  const sampleTokens: FmRenameTemplateToken[] = [
    { kind: 'field', value: 'title', prefix: '', suffix: '', optional: false },
    { kind: 'text', value: ' - ' },
    { kind: 'field', value: 'title', prefix: '', suffix: '', optional: false },
    { kind: 'field', value: 'stem', prefix: '', suffix: '', optional: false },
    { kind: 'field', value: 'ext', prefix: '', suffix: '', optional: false },
  ];

  it('visualizes spaces and deduplicates active overridable fields', () => {
    expect(visualizeSpaces(' - ')).toBe('␣-␣');
    const fields = getActiveOverridableFields(sampleTokens);
    expect(fields.map((f) => f.key)).toEqual(['title', 'ext']);
  });

  it('detects episode/index tokens and non-empty overrides', () => {
    expect(hasEpisodeOrIndexField(sampleTokens)).toBe(false);
    expect(hasEpisodeOrIndexField([...sampleTokens, { kind: 'field', value: 'index' }])).toBe(true);
    expect(hasAnyFieldOverride({ title: '   ' })).toBe(false);
    expect(hasAnyFieldOverride({ title: 'Frieren' })).toBe(true);
  });

  it('creates field tokens from metadata and inserts before ext or at end', () => {
    const yearMeta = FIELD_META_MAP.get('year')!;
    expect(createFieldTokenFromMeta(yearMeta)).toEqual({
      kind: 'field',
      value: 'year',
      prefix: ' (',
      suffix: ')',
      optional: true,
    });

    const { next, insertAt } = insertTokenBeforeExt(sampleTokens, {
      kind: 'field',
      value: 'year',
    });
    expect(insertAt).toBe(sampleTokens.length - 1);
    expect(next[next.length - 1].value).toBe('ext');

    const extInsert = insertTokenBeforeExt(sampleTokens, { kind: 'field', value: 'ext' });
    expect(extInsert.insertAt).toBe(sampleTokens.length);

    const noExtInsert = insertTokenBeforeExt([{ kind: 'field', value: 'title' }], {
      kind: 'text',
      value: '.',
    });
    expect(noExtInsert.insertAt).toBe(1);
  });

  it('updates, removes, moves tokens, and parses dragged index safely', () => {
    const updated = updateTokenAt(sampleTokens, 1, { value: '.' });
    expect(updated[1].value).toBe('.');

    const removed = removeTokenAt(sampleTokens, 4);
    expect(removed.next).toHaveLength(4);
    expect(removed.nextFocusIndex).toBe(3);

    const removedLast = removeTokenAt([{ kind: 'text', value: '.' }], 0);
    expect(removedLast.next).toEqual([]);
    expect(removedLast.nextFocusIndex).toBeNull();

    const moved = moveTokenAt(sampleTokens, 0, 2);
    expect(moved?.map((t) => t.value)).toEqual([' - ', 'title', 'title', 'stem', 'ext']);
    expect(moveTokenAt(sampleTokens, 1, 1)).toBeNull();
    expect(moveTokenAt(sampleTokens, -1, 1)).toBeNull();
    expect(moveTokenAt(sampleTokens, 0, 99)).toBeNull();
    expect(moveTokenAt(sampleTokens, 0.5, 1)).toBeNull();

    expect(parseDraggedTokenIndex('2', 0)).toBe(0);
    expect(parseDraggedTokenIndex(' 2 ', null)).toBe(2);
    expect(parseDraggedTokenIndex('1.5', null)).toBeNull();
    expect(parseDraggedTokenIndex('', null)).toBeNull();
  });
});
