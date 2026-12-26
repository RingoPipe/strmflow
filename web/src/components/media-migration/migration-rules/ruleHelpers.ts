import type {
  MediaMigrationCompletionScope,
  MediaMigrationConnectorClusterPolicy,
  MediaMigrationExecutionMode,
  MediaMigrationGranularity,
  MediaMigrationRule,
  MediaMigrationVersionPolicy,
  SharedMetaSyncMode,
} from '../../../types/mediaCatalog';
import type { SyncTask } from '../../../types/tasks';

export const MIN_QUIET_DAYS = 0;
export const MAX_QUIET_DAYS = 90;

const CRON_FIELD_RE = /^[0-9A-Za-z*,/?#LW-]+$/;

export function validateCronExpr(raw?: string): string | null {
  if (typeof raw !== 'string') return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const fields = trimmed.split(/\s+/);
  if (fields.length !== 5 && fields.length !== 6) {
    return 'Cron 表达式需为 5 段或 6 段（例如 0 4 * * *）';
  }
  for (const field of fields) {
    if (!CRON_FIELD_RE.test(field)) {
      return 'Cron 表达式包含非法字符';
    }
  }
  return null;
}

export function validateSubpath(raw?: string): string | null {
  if (typeof raw !== 'string') return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  if (trimmed.includes('\0')) {
    return '目标子目录不能包含空字符';
  }
  const segments = trimmed.split(/[/\\]+/);
  if (segments.some((seg) => seg === '..')) {
    return '目标子目录不能包含上级路径遍历（..）';
  }
  return null;
}

export function parseGranularity(value: string): MediaMigrationGranularity {
  if (value === 'series' || value === 'season' || value === 'version') {
    return value;
  }
  return 'season';
}

export function parseCompletionScope(value: string): MediaMigrationCompletionScope {
  return value === 'series_ended' ? 'series_ended' : 'season_ended';
}

export function parseVersionPolicy(value: string): MediaMigrationVersionPolicy {
  if (
    value === 'all_versions' ||
    value === 'preferred_groups' ||
    value === 'any_version_quiet_days'
  ) {
    return value;
  }
  return 'all_versions';
}

export function parseExecutionMode(value: string): MediaMigrationExecutionMode {
  return value === 'auto' ? 'auto' : 'approval';
}

export function parseConnectorClusterPolicy(value: string): MediaMigrationConnectorClusterPolicy {
  if (
    value === 'fallback_approval' ||
    value === 'auto_merge' ||
    value === 'migrate_as_is' ||
    value === 'strict'
  ) {
    return value;
  }
  return 'fallback_approval';
}

export function parseSharedMetaMode(value: string): SharedMetaSyncMode {
  return value === 'skip' ? 'skip' : 'copy';
}

export function clampQuietDays(raw: string | number): number {
  const num = typeof raw === 'number' ? raw : Number(raw);
  if (!Number.isFinite(num)) return 0;
  return Math.max(MIN_QUIET_DAYS, Math.min(MAX_QUIET_DAYS, Math.trunc(num)));
}

export interface RuleDraftValidation {
  valid: boolean;
  sameTaskError: boolean;
  error: string | null;
}

export function validateRuleDraft(
  draft: Pick<MediaMigrationRule, 'name' | 'src_task_id' | 'dst_task_id'> &
    Partial<Pick<MediaMigrationRule, 'cron_expr' | 'dst_subpath'>>
): RuleDraftValidation {
  const sameTaskError = Boolean(
    draft.src_task_id && draft.dst_task_id && draft.src_task_id === draft.dst_task_id
  );
  if (!(draft.name ?? '').trim()) {
    return { valid: false, sameTaskError, error: '请输入规则名称' };
  }
  if (!draft.src_task_id || !draft.dst_task_id) {
    return { valid: false, sameTaskError, error: '请选择源同步任务和目标同步任务' };
  }
  if (sameTaskError) {
    return { valid: false, sameTaskError: true, error: '源同步任务与目标同步任务不能相同' };
  }
  const cronError = validateCronExpr(draft.cron_expr);
  if (cronError) {
    return { valid: false, sameTaskError: false, error: cronError };
  }
  const subpathError = validateSubpath(draft.dst_subpath);
  if (subpathError) {
    return { valid: false, sameTaskError: false, error: subpathError };
  }
  return { valid: true, sameTaskError: false, error: null };
}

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
    connector_cluster_policy: 'fallback_approval',
    cron_expr: '0 4 * * *',
    last_run_at: null,
    last_summary: '',
  };
}

export function parsePreferredGroups(groupsText: string): string[] {
  if (typeof groupsText !== 'string') return [];
  return Array.from(
    new Set(
      groupsText
        .split(/[,，;\n]/)
        .map((s) => s.trim())
        .filter(Boolean)
    )
  );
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
    const groups = Array.isArray(rule.preferred_groups) ? rule.preferred_groups : [];
    return `优先组 (${groups.join('/') || '任意'})`;
  }
  return `任一版本 + 静默 ${rule.quiet_days} 天`;
}

export function formatSharedMetaModeLabel(mode?: SharedMetaSyncMode): string {
  return (mode ?? 'copy') === 'skip' ? '不同步（Emby 自刷）' : '复制两边保留';
}

export function formatConnectorClusterPolicyLabel(
  policy?: MediaMigrationConnectorClusterPolicy
): string {
  const resolved = policy ?? 'fallback_approval';
  if (resolved === 'auto_merge') return '自动规范合并';
  if (resolved === 'migrate_as_is') return '原样直接迁移';
  if (resolved === 'strict') return '严格跳过';
  return '降级人工审批';
}
