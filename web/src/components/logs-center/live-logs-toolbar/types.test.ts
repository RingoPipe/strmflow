import { describe, expect, it } from 'vitest';
import { LOG_LEVEL_OPTIONS, getRuntimeDebugButtonMeta } from './types';

describe('live-logs-toolbar types and helpers', () => {
  it('exposes all supported log level filter options in expected order', () => {
    expect(LOG_LEVEL_OPTIONS.map((option) => option.value)).toEqual([
      'ALL',
      'DEBUG',
      'TRACE',
      'INFO',
      'SUCCESS',
      'WARN',
      'ERROR',
    ]);
    expect(LOG_LEVEL_OPTIONS[0]).toEqual({ value: 'ALL', label: '全部级别' });
  });

  it('returns inactive debug metadata when log level status is missing or standard info', () => {
    expect(getRuntimeDebugButtonMeta(null)).toEqual({
      isDebugActive: false,
      isLevelOverridden: false,
      title: '点击开启 Debug 调试日志模式，实时查看同步与底层追踪细节',
      label: 'Debug 模式',
      nextLevel: 'debug',
    });

    expect(
      getRuntimeDebugButtonMeta({
        configured_level: 'info',
        effective_level: 'INFO',
        overridden: false,
      })
    ).toEqual({
      isDebugActive: false,
      isLevelOverridden: false,
      title: '点击开启 Debug 调试日志模式，实时查看同步与底层追踪细节',
      label: 'Debug 模式',
      nextLevel: 'debug',
    });
  });

  it('treats debug and trace effective levels as active debug mode case-insensitively', () => {
    expect(
      getRuntimeDebugButtonMeta({
        configured_level: 'debug',
        effective_level: 'DEBUG',
        overridden: false,
      })
    ).toEqual({
      isDebugActive: true,
      isLevelOverridden: false,
      title: '点击关闭 Debug 调试日志，恢复为标准 info 模式',
      label: 'Debug 已开',
      nextLevel: 'info',
    });

    expect(
      getRuntimeDebugButtonMeta({
        configured_level: 'trace',
        effective_level: 'trace',
        overridden: false,
      })
    ).toEqual({
      isDebugActive: true,
      isLevelOverridden: false,
      title: '点击关闭 Debug 调试日志，恢复为标准 info 模式',
      label: 'Debug 已开',
      nextLevel: 'info',
    });
  });

  it('reports CLI override metadata when startup arguments lock the runtime log level', () => {
    expect(
      getRuntimeDebugButtonMeta({
        configured_level: 'info',
        effective_level: 'quiet',
        overridden: true,
      })
    ).toEqual({
      isDebugActive: false,
      isLevelOverridden: true,
      title: '当前日志级别由启动参数锁定 (quiet)',
      label: 'CLI: quiet',
      nextLevel: 'debug',
    });
  });
});
