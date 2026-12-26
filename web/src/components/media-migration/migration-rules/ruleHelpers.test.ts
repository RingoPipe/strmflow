import { describe, expect, it } from 'vitest';
import type { SyncTask } from '../../../types/tasks';
import {
  emptyDraft,
  formatCompletionScopeLabel,
  formatGranularityLabel,
  formatSharedMetaModeLabel,
  formatVersionPolicyLabel,
  parsePreferredGroups,
} from './ruleHelpers';

describe('ruleHelpers', () => {
  it('builds an empty draft using available task ids as defaults', () => {
    const twoTasks = [
      { id: 't1', name: 'Source' },
      { id: 't2', name: 'Dest' },
    ] as SyncTask[];
    expect(emptyDraft(twoTasks)).toMatchObject({
      id: '',
      name: '',
      enabled: true,
      src_task_id: 't1',
      dst_task_id: 't2',
      granularity: 'season',
      completion_scope: 'season_ended',
      version_policy: 'all_versions',
      shared_meta_mode: 'copy',
      execution_mode: 'approval',
    });

    const singleTask = [{ id: 'only', name: 'Only' }] as SyncTask[];
    expect(emptyDraft(singleTask)).toMatchObject({
      src_task_id: 'only',
      dst_task_id: 'only',
    });

    expect(emptyDraft([])).toMatchObject({
      src_task_id: '',
      dst_task_id: '',
    });
  });

  it('parses preferred groups from comma, full-width comma, semicolon, and newline delimiters', () => {
    expect(parsePreferredGroups('LoliHouse, VCB-Studio，ANi; SweetSub\n  \nNekomoe ')).toEqual([
      'LoliHouse',
      'VCB-Studio',
      'ANi',
      'SweetSub',
      'Nekomoe',
    ]);
    expect(parsePreferredGroups('   ')).toEqual([]);
  });

  it('formats granularity, completion scope, version policy, and shared meta labels', () => {
    expect(formatGranularityLabel('version')).toBe('按单一版本');
    expect(formatGranularityLabel('season')).toBe('按单季');
    expect(formatGranularityLabel('series')).toBe('整部剧集');

    expect(formatCompletionScopeLabel('series_ended')).toBe('全剧完结');
    expect(formatCompletionScopeLabel('season_ended')).toBe('本季完结');

    expect(
      formatVersionPolicyLabel({
        version_policy: 'all_versions',
        preferred_groups: [],
        quiet_days: 7,
      })
    ).toBe('全版本齐集');
    expect(
      formatVersionPolicyLabel({
        version_policy: 'preferred_groups',
        preferred_groups: ['LoliHouse', 'ANi'],
        quiet_days: 7,
      })
    ).toBe('优先组 (LoliHouse/ANi)');
    expect(
      formatVersionPolicyLabel({
        version_policy: 'preferred_groups',
        preferred_groups: [],
        quiet_days: 7,
      })
    ).toBe('优先组 (任意)');
    expect(
      formatVersionPolicyLabel({
        version_policy: 'any_version_quiet_days',
        preferred_groups: [],
        quiet_days: 5,
      })
    ).toBe('任一版本 + 静默 5 天');

    expect(formatSharedMetaModeLabel('skip')).toBe('不同步（Emby 自刷）');
    expect(formatSharedMetaModeLabel('copy')).toBe('复制两边保留');
    expect(formatSharedMetaModeLabel(undefined)).toBe('复制两边保留');
  });
});
