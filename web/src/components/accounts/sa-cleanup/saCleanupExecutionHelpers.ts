import type { SaCleanupReport } from '../../../types/accounts';
import { prefersReducedMotion } from '../../../utils/motion';
import type { ConfirmOptions } from '../../ui/confirmContext';
import {
  buildPoolCleanupFieldErrors,
  buildPoolExecuteConfirmMessage,
  getPoolCleanupValidationToast,
  hasAnyPoolCleanupStage,
} from './saCleanupHelpers';
import type { PoolCleanupStageFlags, PoolCleanupValidationInput, SaCleanupFieldKey } from './types';

export type SaCleanupValidateFields = (
  builder: () => Partial<Record<SaCleanupFieldKey, string | undefined | null | false>>
) => boolean;

export interface PoolCleanupPreflightInput {
  dryRun: boolean;
  report: SaCleanupReport | null;
  stages: PoolCleanupStageFlags;
  validationInput: PoolCleanupValidationInput;
  validateFields: SaCleanupValidateFields;
}

export type PoolCleanupPreflightResult = { ok: true } | { ok: false; errorToast: string | null };

export function validatePoolCleanupExecution({
  dryRun,
  report,
  stages,
  validationInput,
  validateFields,
}: PoolCleanupPreflightInput): PoolCleanupPreflightResult {
  if (!hasAnyPoolCleanupStage(stages)) {
    return { ok: false, errorToast: '请至少勾选 1 个清理阶段' };
  }

  const ok = validateFields(() => buildPoolCleanupFieldErrors(validationInput));
  if (!ok) {
    return { ok: false, errorToast: getPoolCleanupValidationToast(validationInput) };
  }

  if (!dryRun && (!report || !report.dry_run || report.total_matched === 0)) {
    return { ok: false, errorToast: '请先执行 Dry-Run 预览并核对匹配清单' };
  }

  return { ok: true };
}

export function getPoolCleanupResultNotification(
  report: SaCleanupReport,
  dryRun: boolean
): { type: 'info' | 'success'; message: string } {
  if (dryRun) {
    return {
      type: 'info',
      message: `Dry-Run 预览完成：共匹配 ${report.total_matched} 项待清理（尚未改动任何数据）`,
    };
  }
  if (report.errors.length === 0) {
    return {
      type: 'success',
      message: `清理完成：共执行 ${report.total_executed} / ${report.total_matched} 项`,
    };
  }
  return {
    type: 'info',
    message: `清理结束：已执行 ${report.total_executed} 项，含 ${report.errors.length} 条告警或错误`,
  };
}

export function getDirectCleanupExecuteNotification(report: SaCleanupReport): string {
  return `联动清理完成：收回共享盘 ${report.drive_revoked}、移出群组 ${report.org_group_members_removed}、删 GCP SA ${report.gcp_sas_deleted}、删本地 SA ${report.local_sas_deleted}`;
}

export function buildDirectExecuteConfirmOptions(selectedCount: number): ConfirmOptions {
  return {
    title: '执行 SA 联动清理',
    message: `确认对所选 ${selectedCount} 个 SA 执行联动清理？\n仅清理所选 SA，不会移除整个群组或删除号池。`,
    confirmLabel: '确认清理',
  };
}

export function buildPoolExecuteConfirmOptions(
  report: SaCleanupReport,
  poolName: string
): ConfirmOptions {
  return {
    title: '执行号池清理',
    message: buildPoolExecuteConfirmMessage(report, poolName),
    confirmLabel: '确认清理',
  };
}

export function scrollElementIntoView(element: HTMLElement | null): void {
  if (typeof element?.scrollIntoView === 'function') {
    element.scrollIntoView({
      behavior: prefersReducedMotion() ? 'auto' : 'smooth',
      block: 'nearest',
    });
  }
}
