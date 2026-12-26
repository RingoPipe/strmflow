import { describe, expect, it } from 'vitest';
import type { SyncTask } from '../../../types/tasks';
import {
  clampQuietDays,
  emptyDraft,
  formatCompletionScopeLabel,
  formatConnectorClusterPolicyLabel,
  formatGranularityLabel,
  formatSharedMetaModeLabel,
  formatVersionPolicyLabel,
  parseCompletionScope,
  parseConnectorClusterPolicy,
  parseExecutionMode,
  parseGranularity,
  parsePreferredGroups,
  parseSharedMetaMode,
  parseVersionPolicy,
  validateCronExpr,
  validateRuleDraft,
  validateSubpath,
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

    expect(formatConnectorClusterPolicyLabel('fallback_approval')).toBe('降级人工审批');
    expect(formatConnectorClusterPolicyLabel('auto_merge')).toBe('自动规范合并');
    expect(formatConnectorClusterPolicyLabel('migrate_as_is')).toBe('原样直接迁移');
    expect(formatConnectorClusterPolicyLabel('strict')).toBe('严格跳过');
    expect(formatConnectorClusterPolicyLabel(undefined)).toBe('降级人工审批');
  });

  it('safely parses malformed enum strings, clamps quiet_days, and validates rule drafts', () => {
    expect(parseGranularity('series')).toBe('series');
    expect(parseGranularity('version')).toBe('version');
    expect(parseGranularity('unknown')).toBe('season');

    expect(parseCompletionScope('series_ended')).toBe('series_ended');
    expect(parseCompletionScope('bad')).toBe('season_ended');

    expect(parseVersionPolicy('preferred_groups')).toBe('preferred_groups');
    expect(parseVersionPolicy('any_version_quiet_days')).toBe('any_version_quiet_days');
    expect(parseVersionPolicy('invalid')).toBe('all_versions');

    expect(parseExecutionMode('auto')).toBe('auto');
    expect(parseExecutionMode('invalid')).toBe('approval');

    expect(parseSharedMetaMode('skip')).toBe('skip');
    expect(parseSharedMetaMode('invalid')).toBe('copy');

    expect(parseConnectorClusterPolicy('auto_merge')).toBe('auto_merge');
    expect(parseConnectorClusterPolicy('migrate_as_is')).toBe('migrate_as_is');
    expect(parseConnectorClusterPolicy('strict')).toBe('strict');
    expect(parseConnectorClusterPolicy('invalid')).toBe('fallback_approval');

    expect(clampQuietDays(-10)).toBe(0);
    expect(clampQuietDays('abc')).toBe(0);
    expect(clampQuietDays(Number.NaN)).toBe(0);
    expect(clampQuietDays('14.8')).toBe(14);
    expect(clampQuietDays(120)).toBe(90);

    expect(validateRuleDraft({ name: '   ', src_task_id: 't1', dst_task_id: 't2' })).toEqual({
      valid: false,
      sameTaskError: false,
      error: '请输入规则名称',
    });
    expect(validateRuleDraft({ name: 'ok', src_task_id: '', dst_task_id: 't2' })).toEqual({
      valid: false,
      sameTaskError: false,
      error: '请选择源同步任务和目标同步任务',
    });
    expect(validateRuleDraft({ name: 'ok', src_task_id: 't1', dst_task_id: 't1' })).toEqual({
      valid: false,
      sameTaskError: true,
      error: '源同步任务与目标同步任务不能相同',
    });
    expect(validateRuleDraft({ name: 'ok', src_task_id: 't1', dst_task_id: 't2' })).toEqual({
      valid: true,
      sameTaskError: false,
      error: null,
    });
  });

  it('validates cron expressions, target subpaths, and deduplicates preferred groups', () => {
    expect(validateCronExpr('')).toBeNull();
    expect(validateCronExpr('0 4 * * *')).toBeNull();
    expect(validateCronExpr('*/15 0-23 1,15 * 0-6')).toBeNull();
    expect(validateCronExpr('0 0 4 * * ?')).toBe(
      'Cron 表达式需为 5 段（分 时 日 月 周，例如 0 4 * * *）'
    );
    expect(validateCronExpr('0 4 *')).toBe(
      'Cron 表达式需为 5 段（分 时 日 月 周，例如 0 4 * * *）'
    );
    expect(validateCronExpr('0 4 * * MON')).toBe('Cron 表达式仅支持数字及 * , / - 符号');
    expect(validateCronExpr('0 4 * * ?')).toBe('Cron 表达式仅支持数字及 * , / - 符号');
    expect(validateCronExpr(`${'0,'.repeat(65)}0 4 * * *`)).toBe(
      'Cron 表达式长度不能超过 128 字节'
    );

    expect(validateSubpath('')).toBeNull();
    expect(validateSubpath('2026Q1/Anime')).toBeNull();
    expect(validateSubpath('/abs/path')).toBe('目标子目录不能以路径分隔符开头');
    expect(validateSubpath('\\abs\\path')).toBe('目标子目录不能以路径分隔符开头');
    expect(validateSubpath('../secret')).toBe('目标子目录不能包含 . 或 .. 路径段');
    expect(validateSubpath('dir/..')).toBe('目标子目录不能包含 . 或 .. 路径段');
    expect(validateSubpath('dir/./sub')).toBe('目标子目录不能包含 . 或 .. 路径段');
    expect(validateSubpath('bad\0path')).toBe('目标子目录不能包含控制字符');
    expect(validateSubpath('bad\x1fpath')).toBe('目标子目录不能包含控制字符');
    expect(validateSubpath('a'.repeat(1025))).toBe('目标子目录长度不能超过 1024 字节');

    expect(
      validateRuleDraft({
        name: 'ok',
        src_task_id: 't1',
        dst_task_id: 't2',
        cron_expr: '0 4 *',
      })
    ).toEqual({
      valid: false,
      sameTaskError: false,
      error: 'Cron 表达式需为 5 段（分 时 日 月 周，例如 0 4 * * *）',
    });

    expect(
      validateRuleDraft({
        name: 'ok',
        src_task_id: 't1',
        dst_task_id: 't2',
        dst_subpath: 'a/../b',
      })
    ).toEqual({
      valid: false,
      sameTaskError: false,
      error: '目标子目录不能包含 . 或 .. 路径段',
    });

    expect(parsePreferredGroups('LoliHouse, ANi, LoliHouse, ANi')).toEqual(['LoliHouse', 'ANi']);
  });
});
