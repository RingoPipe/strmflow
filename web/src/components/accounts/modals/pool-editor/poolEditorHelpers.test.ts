import { describe, expect, it } from 'vitest';
import {
  DEFAULT_COOLDOWN_BASE_SECS,
  POOL_STRATEGY_OPTIONS,
  canSavePool,
  parseCooldownBaseSecs,
  resolvePoolCopySaEmailsTitle,
  resolvePoolEditorTitle,
  resolvePoolNameError,
} from './poolEditorHelpers';

describe('poolEditorHelpers', () => {
  it('resolves create and edit modal titles', () => {
    expect(resolvePoolEditorTitle({ name: '' })).toBe('新建 Google 号池');
    expect(resolvePoolEditorTitle({ id: 'pool-1', name: '主力池' })).toBe('编辑号池 - 主力池');
  });

  it('resolves pool name validation error with server error precedence', () => {
    expect(resolvePoolNameError('', false)).toBeUndefined();
    expect(resolvePoolNameError('   ', true)).toBe('请填写号池名称');
    expect(resolvePoolNameError('影视池', true)).toBeUndefined();
    expect(resolvePoolNameError('影视池', false, '名称已存在')).toBe('名称已存在');
    expect(resolvePoolNameError('', true, '服务端错误')).toBe('服务端错误');
  });

  it('computes save readiness from trimmed name and saving flag', () => {
    expect(canSavePool('', false)).toBe(false);
    expect(canSavePool('   ', false)).toBe(false);
    expect(canSavePool('主力池', true)).toBe(false);
    expect(canSavePool('主力池', false)).toBe(true);
  });

  it('parses cooldown base seconds with fallback to default on falsy or non-numeric input', () => {
    expect(parseCooldownBaseSecs('0')).toBe(DEFAULT_COOLDOWN_BASE_SECS);
    expect(parseCooldownBaseSecs('')).toBe(DEFAULT_COOLDOWN_BASE_SECS);
    expect(parseCooldownBaseSecs('abc')).toBe(DEFAULT_COOLDOWN_BASE_SECS);
    expect(parseCooldownBaseSecs('120')).toBe(120);
  });

  it('exposes all pool strategy options and copy SA emails modal title', () => {
    expect(POOL_STRATEGY_OPTIONS.map((o) => o.value)).toEqual([
      'least_inflight',
      'round_robin',
      'failover',
    ]);
    expect(resolvePoolCopySaEmailsTitle('影视并发池')).toBe(
      '复制 SA 邮箱（每批 10 个） - 影视并发池'
    );
  });
});
