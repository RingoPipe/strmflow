import { describe, expect, it } from 'vitest';
import {
  areOpenListConfigsEqual,
  createDefaultOpenListConfig,
  isOpenListDrive,
  parseOpenListConfig,
  type OpenListSourceConfig,
} from './drives';

describe('types/drives OpenList helpers', () => {
  it('identifies OpenList drives accurately via isOpenListDrive', () => {
    expect(isOpenListDrive({ provider_type: 'open_list' })).toBe(true);
    expect(isOpenListDrive({ provider_type: 'google_drive' })).toBe(false);
    expect(isOpenListDrive({})).toBe(false);
    expect(isOpenListDrive(null)).toBe(false);
    expect(isOpenListDrive(undefined)).toBe(false);
  });

  it('creates independent default OpenList config objects', () => {
    const first = createDefaultOpenListConfig();
    const second = createDefaultOpenListConfig();
    expect(first).toEqual({
      host: '',
      token: '',
      root_path: '/',
      password: '',
      qps_limit: 1,
      jitter_min_ms: 200,
      jitter_max_ms: 600,
      per_page: 100,
      max_depth: 12,
      force_refresh: false,
      prune_unchanged_dirs: false,
    });
    expect(first).not.toBe(second);
  });

  it('compares OpenList configs across every field', () => {
    const base = createDefaultOpenListConfig();
    expect(areOpenListConfigsEqual(base, createDefaultOpenListConfig())).toBe(true);

    const mutations: Partial<OpenListSourceConfig>[] = [
      { host: 'http://127.0.0.1:5244' },
      { token: 'tok' },
      { root_path: '/Media' },
      { password: 'secret' },
      { qps_limit: 5 },
      { jitter_min_ms: 100 },
      { jitter_max_ms: 900 },
      { per_page: 50 },
      { max_depth: 20 },
      { force_refresh: true },
      { prune_unchanged_dirs: true },
    ];

    for (const patch of mutations) {
      expect(areOpenListConfigsEqual(base, { ...base, ...patch })).toBe(false);
    }
  });

  it('returns defaults for empty, malformed, and non-object JSON inputs in parseOpenListConfig', () => {
    const defaults = createDefaultOpenListConfig();
    expect(parseOpenListConfig()).toEqual(defaults);
    expect(parseOpenListConfig(null)).toEqual(defaults);
    expect(parseOpenListConfig('')).toEqual(defaults);
    expect(parseOpenListConfig('   ')).toEqual(defaults);
    expect(parseOpenListConfig('{invalid json')).toEqual(defaults);
    expect(parseOpenListConfig('null')).toEqual(defaults);
    expect(parseOpenListConfig('[]')).toEqual(defaults);
    expect(parseOpenListConfig('123')).toEqual(defaults);
    expect(parseOpenListConfig('"text"')).toEqual(defaults);
    expect(parseOpenListConfig('true')).toEqual(defaults);
  });

  it('parses valid overrides and falls back to defaults for empty root_path or invalid field types', () => {
    const full = parseOpenListConfig(
      JSON.stringify({
        host: 'https://alist.example.com',
        token: 'abc-123',
        root_path: '/Anime',
        password: 'pw',
        qps_limit: 4,
        jitter_min_ms: 50,
        jitter_max_ms: 150,
        per_page: 200,
        max_depth: 8,
        force_refresh: true,
        prune_unchanged_dirs: true,
      })
    );
    expect(full).toEqual({
      host: 'https://alist.example.com',
      token: 'abc-123',
      root_path: '/Anime',
      password: 'pw',
      qps_limit: 4,
      jitter_min_ms: 50,
      jitter_max_ms: 150,
      per_page: 200,
      max_depth: 8,
      force_refresh: true,
      prune_unchanged_dirs: true,
    });

    const partialInvalid = parseOpenListConfig(
      JSON.stringify({
        host: 42,
        token: null,
        root_path: '',
        password: false,
        qps_limit: '5',
        jitter_min_ms: null,
        jitter_max_ms: 'bad',
        per_page: false,
        max_depth: {},
        force_refresh: 'true',
        prune_unchanged_dirs: 1,
      })
    );
    expect(partialInvalid).toEqual(createDefaultOpenListConfig());
    expect(parseOpenListConfig(JSON.stringify({ root_path: '   ' })).root_path).toBe('/');

    const negativeBounds = parseOpenListConfig(
      JSON.stringify({
        qps_limit: -1,
        jitter_min_ms: -50,
        jitter_max_ms: -10,
        per_page: 0,
        max_depth: -2,
      })
    );
    expect(negativeBounds).toEqual(createDefaultOpenListConfig());
  });
});
