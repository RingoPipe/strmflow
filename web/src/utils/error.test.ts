import { describe, expect, it } from 'vitest';
import { getErrorMessage } from './error';

describe('getErrorMessage', () => {
  it('extracts message from Error instances', () => {
    expect(getErrorMessage(new Error('Network timeout'))).toBe('Network timeout');
    expect(getErrorMessage(new TypeError('Invalid URL'))).toBe('Invalid URL');
  });

  it('uses fallback for Error instances with empty or whitespace message', () => {
    expect(getErrorMessage(new Error(''))).toBe('未知错误');
    expect(getErrorMessage(new Error('   '), '操作失败')).toBe('操作失败');
  });

  it('returns non-empty strings and falls back for empty strings', () => {
    expect(getErrorMessage('permission denied')).toBe('permission denied');
    expect(getErrorMessage('', '加载失败')).toBe('加载失败');
    expect(getErrorMessage('   ', '加载失败')).toBe('加载失败');
  });

  it('extracts string message field from plain error-like objects', () => {
    expect(getErrorMessage({ message: 'HTTP 502 Bad Gateway' })).toBe('HTTP 502 Bad Gateway');
    expect(getErrorMessage({ message: '   ' }, 'fallback')).toBe('fallback');
    expect(getErrorMessage({ message: 404 })).toBe('{"message":404}');
  });

  it('serializes plain objects without message and handles circular references safely', () => {
    expect(getErrorMessage({ code: 500, detail: 'boom' })).toBe('{"code":500,"detail":"boom"}');
    expect(getErrorMessage({}, '空对象错误')).toBe('空对象错误');

    const circular: Record<string, unknown> = {};
    circular.self = circular;
    expect(getErrorMessage(circular, '循环引用错误')).toBe('循环引用错误');
  });

  it('handles null, undefined, and primitive values', () => {
    expect(getErrorMessage(null)).toBe('未知错误');
    expect(getErrorMessage(undefined, '未知错误')).toBe('未知错误');
    expect(getErrorMessage(503)).toBe('503');
    expect(getErrorMessage(false)).toBe('false');
    expect(getErrorMessage(Symbol('boom'))).toBe('Symbol(boom)');
    expect(getErrorMessage(BigInt(42))).toBe('42');
  });

  it('handles hostile throwing message getters and null-prototype objects safely', () => {
    const hostile = Object.defineProperty({}, 'message', {
      enumerable: true,
      get() {
        throw new Error('getter exploded');
      },
    });
    expect(getErrorMessage(hostile, '安全兜底')).toBe('安全兜底');

    const nullProto = Object.assign(Object.create(null) as Record<string, unknown>, {
      message: 'null-proto error',
    });
    expect(getErrorMessage(nullProto)).toBe('null-proto error');
  });
});
