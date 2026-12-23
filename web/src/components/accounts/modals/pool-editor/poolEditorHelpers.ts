import type { PoolScheduleStrategy } from '../../../../types/accounts';
import type { EditingPoolDraft } from './poolEditorTypes';

export const DEFAULT_COOLDOWN_BASE_SECS = 15;

export const POOL_STRATEGY_OPTIONS: ReadonlyArray<{
  value: PoolScheduleStrategy;
  label: string;
}> = [
  { value: 'least_inflight', label: '最小并发 + 健康度优先（推荐）' },
  { value: 'round_robin', label: '轮询分发（Round-Robin）' },
  { value: 'failover', label: '主备故障转移（撞限流自动切备用）' },
];

export function resolvePoolEditorTitle(editingPool: Pick<EditingPoolDraft, 'id' | 'name'>): string {
  return editingPool.id ? `编辑号池 - ${editingPool.name}` : '新建 Google 号池';
}

export function resolvePoolNameError(
  name: string,
  nameTouched: boolean,
  serverError?: string
): string | undefined {
  return serverError ?? (nameTouched && !name.trim() ? '请填写号池名称' : undefined);
}

export function canSavePool(name: string, saving: boolean): boolean {
  return !saving && Boolean(name.trim());
}

export function parseCooldownBaseSecs(rawValue: string): number {
  return Number(rawValue) || DEFAULT_COOLDOWN_BASE_SECS;
}

export function resolvePoolCopySaEmailsTitle(poolName: string): string {
  return `复制 SA 邮箱（每批 10 个） - ${poolName}`;
}
