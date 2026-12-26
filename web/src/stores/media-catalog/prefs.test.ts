import { beforeEach, describe, expect, it } from 'vitest';
import { clearStoredPrefs, PREFS_STORAGE_KEY, readStoredPrefs, writeStoredPrefs } from './prefs';
import type { MediaCatalogStoreState } from './types';

function makeState(overrides: Partial<MediaCatalogStoreState> = {}): MediaCatalogStoreState {
  return {
    tasks: [],
    tasksLoaded: false,
    subTab: 'wall',
    srcTaskId: 't1',
    dstTaskId: 't2',
    filter: 'all',
    density: 'compact',
    search: '',
    catalogByTaskId: {},
    loadingTaskId: null,
    detailByKey: {},
    rules: null,
    rulesLoading: false,
    posterBust: 0,
    ...overrides,
  };
}

describe('media-catalog prefs', () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it('writes, reads, and clears valid preferences', () => {
    writeStoredPrefs(
      makeState({
        srcTaskId: 'src-a',
        dstTaskId: 'dst-b',
        subTab: 'rules',
        filter: 'ready',
        density: 'comfortable',
      })
    );

    expect(readStoredPrefs()).toEqual({
      srcTaskId: 'src-a',
      dstTaskId: 'dst-b',
      subTab: 'rules',
      filter: 'ready',
      density: 'comfortable',
    });

    clearStoredPrefs();
    expect(readStoredPrefs()).toEqual({});
  });

  it('ignores invalid enum values and malformed JSON', () => {
    window.localStorage.setItem(
      PREFS_STORAGE_KEY,
      JSON.stringify({
        srcTaskId: 123,
        dstTaskId: 'dst-1',
        subTab: 'unknown',
        filter: 'invalid',
        density: 'giant',
      })
    );
    expect(readStoredPrefs()).toEqual({ dstTaskId: 'dst-1' });

    window.localStorage.setItem(PREFS_STORAGE_KEY, '{not-json');
    expect(readStoredPrefs()).toEqual({});
  });
});
