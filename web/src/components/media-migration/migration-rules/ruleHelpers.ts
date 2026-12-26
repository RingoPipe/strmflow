import type {
  MediaMigrationCompletionScope,
  MediaMigrationGranularity,
  MediaMigrationRule,
  SharedMetaSyncMode,
} from '../../../types/mediaCatalog';
import type { SyncTask } from '../../../types/tasks';

export function emptyDraft(tasks: SyncTask[]): MediaMigrationRule {
  return {
    id: '',
    name: '',
    enabled: true,
    src_task_id: tasks[0]?.id ?? '',
    dst_task_id: tasks[1]?.id ?? tasks[0]?.id ?? '',
    dst_subpath: '',
    granularity: 'season',
    completion_scope: 'season_ended',
    version_policy: 'all_versions',
    preferred_groups: [],
    quiet_days: 7,
    conflict_policy: 'skip_existing',
    shared_meta_mode: 'copy',
    refresh_emby: true,
    refresh_rclone: true,
    execution_mode: 'approval',
    cron_expr: '0 4 * * *',
    last_run_at: null,
    last_summary: '',
  };
}

export function parsePreferredGroups(groupsText: string): string[] {
  return groupsText
    .split(/[,，;\n]/)
    .map((s) => s.trim())
    .filter(Boolean);
}

export function formatGranularityLabel(granularity: MediaMigrationGranularity): string {
  if (granularity === 'version') return '按单一版本';
  if (granularity === 'season') return '按单季';
  return '整部剧集';
}

export function formatCompletionScopeLabel(scope: MediaMigrationCompletionScope): string {
  return scope === 'series_ended' ? '全剧完结' : '本季完结';
}

export function formatVersionPolicyLabel(
  rule: Pick<MediaMigrationRule, 'version_policy' | 'preferred_groups' | 'quiet_days'>
): string {
  if (rule.version_policy === 'all_versions') return '全版本齐集';
  if (rule.version_policy === 'preferred_groups') {
    return `优先组 (${rule.preferred_groups.join('/') || '任意'})`;
  }
  return `任一版本 + 静默 ${rule.quiet_days} 天`;
}

export function formatSharedMetaModeLabel(mode?: SharedMetaSyncMode): string {
  return (mode ?? 'copy') === 'skip' ? '不同步（Emby 自刷）' : '复制两边保留';
}
