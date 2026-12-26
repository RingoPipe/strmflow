import { describe, expect, it } from 'vitest';
import type { UpdateStatusSnapshot } from '../../types/config';
import {
  CAPABILITY_LABEL,
  clampCheckIntervalHours,
  formatApplyButtonLabel,
  formatCapabilityLabel,
  parseHealthzBootId,
} from './systemUpdateHelpers';

function makeSnapshot(overrides: Partial<UpdateStatusSnapshot> = {}): UpdateStatusSnapshot {
  return {
    current_version: '0.3.3',
    current_commit: '958231e',
    current_channel: 'stable',
    effective_channel: 'stable',
    capability: 'docker_socket',
    can_self_update: true,
    in_docker: true,
    container_image: 'ghcr.io/ringopipe/strmflow:latest',
    target_image: 'ghcr.io/ringopipe/strmflow:latest',
    compose_drift_warning: null,
    pinned_tag_warning: null,
    manual_command: null,
    applying: false,
    last_error: null,
    latest: null,
    ...overrides,
  };
}

describe('systemUpdateHelpers', () => {
  it('clamps check interval hours within 1..168 and falls back to 6 on invalid or zero input', () => {
    expect(clampCheckIntervalHours('12')).toBe(12);
    expect(clampCheckIntervalHours('1')).toBe(1);
    expect(clampCheckIntervalHours('168')).toBe(168);
    expect(clampCheckIntervalHours('500')).toBe(168);
    expect(clampCheckIntervalHours('-5')).toBe(1);
    expect(clampCheckIntervalHours('0')).toBe(6);
    expect(clampCheckIntervalHours('')).toBe(6);
    expect(clampCheckIntervalHours('abc')).toBe(6);
  });

  it('parses trimmed non-empty boot_id strings and rejects invalid payloads', () => {
    expect(parseHealthzBootId(null)).toBeNull();
    expect(parseHealthzBootId(undefined)).toBeNull();
    expect(parseHealthzBootId('boot-1')).toBeNull();
    expect(parseHealthzBootId(42)).toBeNull();
    expect(parseHealthzBootId({})).toBeNull();
    expect(parseHealthzBootId({ boot_id: 123 })).toBeNull();
    expect(parseHealthzBootId({ boot_id: '   ' })).toBeNull();
    expect(parseHealthzBootId({ boot_id: '  boot-abc  ' })).toBe('boot-abc');
  });

  it('formats capability labels for loading, missing status, and all deployment capabilities', () => {
    expect(formatCapabilityLabel(true, null)).toBe('正在探测当前部署模式...');
    expect(formatCapabilityLabel(false, null)).toBe('未能获取更新能力状态');

    for (const capability of Object.keys(CAPABILITY_LABEL) as Array<
      keyof typeof CAPABILITY_LABEL
    >) {
      expect(formatCapabilityLabel(false, makeSnapshot({ capability }))).toBe(
        CAPABILITY_LABEL[capability]
      );
      expect(formatCapabilityLabel(true, makeSnapshot({ capability }))).toBe(
        CAPABILITY_LABEL[capability]
      );
    }
  });

  it('formats apply button labels for restarting, applying, versioned, and unversioned states', () => {
    expect(
      formatApplyButtonLabel({ restarting: true, applying: true, latestVersion: 'v0.3.4' })
    ).toBe('正在重启恢复...');
    expect(
      formatApplyButtonLabel({ restarting: false, applying: true, latestVersion: 'v0.3.4' })
    ).toBe('更新执行中...');
    expect(
      formatApplyButtonLabel({ restarting: false, applying: false, latestVersion: 'v0.3.4' })
    ).toBe('立即更新 (v0.3.4)');
    expect(formatApplyButtonLabel({ restarting: false, applying: false })).toBe('立即更新');
  });
});
