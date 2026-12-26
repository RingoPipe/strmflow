import { describe, expect, it } from 'vitest';
import type { PathRule, RegexMappingRule } from '../../../types/common';
import {
  validateHeaderEntries,
  validatePathRules,
  validateRegexPattern,
  validateRegexRules,
} from './ruleValidation';

describe('ruleValidation', () => {
  it('validates path rules for empty/whitespace prefixes and duplicates', () => {
    expect(validatePathRules(null as unknown as PathRule[])).toEqual([]);
    expect(
      validatePathRules([
        { from_prefix: '', to_prefix: '' },
        { from_prefix: '   ', to_prefix: '/mnt/a' },
        { from_prefix: '', to_prefix: '/mnt/b' },
        { from_prefix: '/gd/movies', to_prefix: '/mnt/movies' },
        { from_prefix: '/gd/movies ', to_prefix: '/mnt/dup' },
        { from_prefix: '/gd/tv', to_prefix: '   ' },
      ])
    ).toEqual([
      {},
      { fromError: '源路径前缀不能为空' },
      { fromError: '源路径前缀不能为空' },
      {},
      { fromError: '存在重复的源路径前缀' },
      { toError: '目标路径前缀不能为空白字符' },
    ]);
  });

  it('validates regex patterns including Rust inline flags and malformed syntax', () => {
    expect(validateRegexPattern('^/my-drive/(.*)$')).toBeNull();
    expect(validateRegexPattern('(?i)^/anime/(.*)$')).toBeNull();
    expect(validateRegexPattern('(?-i)(?m)^/movies/(.*)$')).toBeNull();
    expect(validateRegexPattern('^/unclosed(')).toBe('正则表达式语法无效');
    expect(validateRegexPattern('[a-z')).toBe('正则表达式语法无效');
    expect(validateRegexPattern('*invalid')).toBe('正则表达式语法无效');
  });

  it('validates regex rules for empty, malformed, and duplicate patterns', () => {
    expect(validateRegexRules(undefined as unknown as RegexMappingRule[])).toEqual([]);
    expect(
      validateRegexRules([
        { regex: '', replacement: '' },
        { regex: '   ', replacement: '/x' },
        { regex: '', replacement: '/y' },
        { regex: '^/broken(', replacement: '/z' },
        { regex: '^/a/(.*)$', replacement: '/b/$1' },
        { regex: '^/a/(.*)$', replacement: '/c/$1' },
      ])
    ).toEqual([
      {},
      { regexError: '正则表达式不能为空' },
      { regexError: '正则表达式不能为空' },
      { regexError: '正则表达式语法无效' },
      {},
      { regexError: '存在重复的正则表达式' },
    ]);
  });

  it('validates header entries for empty names, illegal tokens, case-insensitive duplicates, and CRLF values', () => {
    expect(validateHeaderEntries(null as unknown as Array<[string, string]>)).toEqual([]);
    expect(
      validateHeaderEntries([
        ['Authorization', 'Bearer tok'],
        ['authorization', 'Bearer other'],
        ['', 'val'],
        ['   ', 'val'],
        ['Bad Header:Name', 'val'],
        ['X-Good', 'line1\r\nline2'],
      ])
    ).toEqual([
      {},
      { keyError: '存在重复的请求头名称' },
      { keyError: '请求头名称不能为空' },
      { keyError: '请求头名称不能为空' },
      { keyError: '请求头名称包含非法字符' },
      { valueError: '请求头值不能包含换行符' },
    ]);
  });
});
