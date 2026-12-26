import { AlertTriangle, Check } from 'lucide-react';
import type { DriveRecord } from '../../../types/drives';
import { FilterSelect } from '../../ui/FormControls';
import { MetaTag } from '../../ui/PrecisionPrimitives';
import type { RoleBreakdown } from './poolListHelpers';

interface PoolRoleSummaryBarProps {
  selectableDrives: DriveRecord[];
  activeRoleDriveId: string;
  activeRoleDrive: DriveRecord | undefined;
  roleBreakdown: RoleBreakdown;
  onSelectDrive: (driveId: string) => void;
}

export function PoolRoleSummaryBar({
  selectableDrives,
  activeRoleDriveId,
  activeRoleDrive,
  roleBreakdown,
  onSelectDrive,
}: PoolRoleSummaryBarProps) {
  const {
    roleMgr,
    roleCm,
    roleContrib,
    roleViewer,
    roleNoAccess,
    roleUnknown,
    writableUnlocked,
    cloudWritableLocked,
  } = roleBreakdown;

  return (
    <div className="px-4 py-2.5 bg-surface-subtle/60 border-b border-border-subtle flex flex-wrap items-center justify-between gap-2 text-xs">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-[11px] font-medium text-ink-muted">权限视图</span>
        <FilterSelect
          label="权限视图网盘"
          size="compact"
          value={activeRoleDriveId}
          onChange={(e) => onSelectDrive(e.target.value)}
          className="lg:text-[11px] text-ink-secondary"
        >
          {selectableDrives.map((d) => (
            <option key={d.drive_id} value={d.drive_id}>
              {d.drive_name}
            </option>
          ))}
        </FilterSelect>
        {roleMgr > 0 && <MetaTag>管理员 {roleMgr}</MetaTag>}
        <MetaTag className={roleCm > 0 ? 'text-ink-primary' : 'text-ink-muted'}>
          内容管理员 {roleCm}
        </MetaTag>
        {roleContrib > 0 && <MetaTag>贡献者 {roleContrib}</MetaTag>}
        <MetaTag className={roleViewer > 0 ? 'text-ink-primary' : 'text-ink-muted'}>
          查看者 {roleViewer}
        </MetaTag>
        {roleNoAccess > 0 && (
          <MetaTag className="border-border-danger bg-surface-danger text-ink-danger">
            无权限 {roleNoAccess}
          </MetaTag>
        )}
        {roleUnknown > 0 && <MetaTag className="text-ink-muted">未检测 {roleUnknown}</MetaTag>}
      </div>
      <div className="text-[11px]" aria-live="polite" aria-atomic="true">
        {writableUnlocked > 0 ? (
          <span className="inline-flex items-center gap-1 text-ink-success font-medium">
            <Check className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>{writableUnlocked} 个可写账号就绪（支持拉树 / 拉元数据 / 云端去重与回传）</span>
          </span>
        ) : cloudWritableLocked > 0 ? (
          <span className="inline-flex items-center gap-1 text-ink-warning font-medium">
            <AlertTriangle className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>
              有 {cloudWritableLocked}{' '}
              个云端内容管理员，但均开启了本地只读锁（关闭只读锁即可写入/去重）
            </span>
          </span>
        ) : roleViewer > 0 && roleUnknown === 0 ? (
          <span className="text-ink-secondary">
            只读并发池（可并发拉树与拉元数据；如需云端去重请另配「内容管理员」SA）
          </span>
        ) : (
          <span className="text-ink-muted">
            点击右上角「检测网盘权限」识别各成员在「{activeRoleDrive?.drive_name || '目标盘'}
            」中的真实角色
          </span>
        )}
      </div>
    </div>
  );
}
