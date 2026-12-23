import type { SaProvisionRunReport } from '../../../../types/accounts';
import type { RunButtonLabelParams } from './types';

export function formatRunButtonLabel({
  running,
  sourceMode,
  saCount,
  authMode,
  driveAdminAccountId,
  selectedDriveCount,
}: RunButtonLabelParams): string {
  if (running) return '正在温和执行中（可在右上角任务抽屉暂停/停止）...';
  const prefix = sourceMode === 'generate' ? `签发 ${saCount} 个 SA` : '读取所选号池 SA';
  if (authMode === 'generate_only') return `开始${prefix}（仅入池不授权）`;
  if (authMode === 'org_group') {
    return driveAdminAccountId
      ? `${prefix} + 自动拉入域名群组 + 授权 ${selectedDriveCount} 个网盘`
      : `${prefix} + 自动拉入域名群组（网盘加群留待手动）`;
  }
  if (authMode === 'free_group') {
    return driveAdminAccountId
      ? `${prefix} + 生成分批复制 + 自动加免费群组到 ${selectedDriveCount} 个网盘`
      : `${prefix} + 生成 10 个一批复制清单（手动加群）`;
  }
  return `${prefix} + 管理员直加到 ${selectedDriveCount} 个共享盘`;
}

export function formatSaProvisionReceiptSummary(report: SaProvisionRunReport | null): string {
  if (!report) return '';
  const parts: string[] = [
    report.cancelled ? '执行回执：已手动停止' : '执行回执已完成',
    `耗时 ${(report.duration_ms / 1000).toFixed(1)}s`,
  ];
  if (report.created_sa_count > 0) {
    parts.push(`新签发 SA ${report.created_sa_count} 个`);
  }
  parts.push(`目标 SA 共 ${report.target_sa_emails.length} 个`);
  if (report.group_members_added > 0 || report.group_members_skipped > 0) {
    parts.push(`群组拉人新增 ${report.group_members_added}、跳过 ${report.group_members_skipped}`);
  }
  if (
    report.drive_perms_created > 0 ||
    report.drive_perms_updated > 0 ||
    report.drive_perms_skipped > 0
  ) {
    parts.push(
      `网盘权限新增 ${report.drive_perms_created}、更新 ${report.drive_perms_updated}、跳过 ${report.drive_perms_skipped}`
    );
  }
  return parts.join('，');
}
