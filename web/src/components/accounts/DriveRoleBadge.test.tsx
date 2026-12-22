import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { AccountDriveRole } from '../../types/accounts';
import { DriveRoleBadge } from './DriveRoleBadge';
import { driveRoleMeta, formatDriveRoleBadge, normalizeDriveRole } from './driveRoleHelpers';

function makeDriveRole(overrides: Partial<AccountDriveRole> = {}): AccountDriveRole {
  return {
    account_id: 'acc-1',
    drive_id: 'drv-1',
    role: 'viewer',
    can_read: true,
    can_upload: false,
    can_trash_move: false,
    error: '',
    checked_at: '',
    ...overrides,
  };
}

describe('DriveRoleBadge helpers and component', () => {
  it('normalizes Google Drive API and canonical role aliases', () => {
    expect(normalizeDriveRole('manager')).toBe('manager');
    expect(normalizeDriveRole(' organizer ')).toBe('manager');
    expect(normalizeDriveRole('content_manager')).toBe('content_manager');
    expect(normalizeDriveRole('fileOrganizer')).toBe('content_manager');
    expect(normalizeDriveRole('contributor')).toBe('contributor');
    expect(normalizeDriveRole('writer')).toBe('contributor');
    expect(normalizeDriveRole('commenter')).toBe('commenter');
    expect(normalizeDriveRole('viewer')).toBe('viewer');
    expect(normalizeDriveRole('reader')).toBe('viewer');
    expect(normalizeDriveRole('no_access')).toBe('no_access');
    expect(normalizeDriveRole('error')).toBe('error');
    expect(normalizeDriveRole('custom_unknown')).toBe('unknown');
    expect(normalizeDriveRole(undefined)).toBe('unknown');
    expect(normalizeDriveRole(null)).toBe('unknown');
  });

  it('builds driveRoleMeta and formatDriveRoleBadge outputs for all states', () => {
    expect(driveRoleMeta(undefined).label).toBe('未检测');
    expect(
      driveRoleMeta(makeDriveRole({ role: 'organizer', checked_at: '2026-01-02T03:04:05Z' }))
    ).toMatchObject({
      label: '管理员',
    });
    expect(
      driveRoleMeta(makeDriveRole({ role: 'organizer', checked_at: '2026-01-02T03:04:05Z' })).title
    ).toContain('检测于');
    expect(driveRoleMeta(makeDriveRole({ role: 'fileOrganizer' })).label).toBe('内容管理员');
    expect(driveRoleMeta(makeDriveRole({ role: 'writer' })).label).toBe('贡献者');
    expect(driveRoleMeta(makeDriveRole({ role: 'commenter' })).label).toBe('评论者');
    expect(driveRoleMeta(makeDriveRole({ role: 'reader' })).label).toBe('查看者');
    expect(
      driveRoleMeta(makeDriveRole({ role: 'no_access', error: '404 not found' }))
    ).toMatchObject({
      label: '无权限',
      title: '404 not found',
    });
    expect(driveRoleMeta(makeDriveRole({ role: 'error', error: '' }))).toMatchObject({
      label: '检测失败',
      title: '权限探测请求异常',
    });

    expect(formatDriveRoleBadge('manager').label).toBe('管理员');
    expect(formatDriveRoleBadge('content_manager').label).toBe('内容管理员');
    expect(formatDriveRoleBadge('contributor').label).toBe('贡献者');
    expect(formatDriveRoleBadge('commenter').label).toBe('评论者');
    expect(formatDriveRoleBadge('viewer').label).toBe('查看者');
    expect(formatDriveRoleBadge('no_access').label).toBe('无权限');
    expect(formatDriveRoleBadge('error').label).toBe('探测异常');
    expect(formatDriveRoleBadge(undefined).label).toBe('未探测');
  });

  it('renders compact and string variants with optional prefix', () => {
    const { rerender } = render(<DriveRoleBadge role="fileOrganizer" prefix="权限：" />);
    expect(screen.getByText('权限：内容管理员')).toBeInTheDocument();

    rerender(<DriveRoleBadge role={makeDriveRole({ role: 'error' })} variant="compact" />);
    expect(screen.getByText('探测异常')).toBeInTheDocument();
  });

  it('renders full variant with write-capability and read-only lock secondary indicators', () => {
    const { rerender } = render(
      <DriveRoleBadge
        role={makeDriveRole({ role: 'content_manager', can_trash_move: true })}
        readOnlyLock={true}
      />
    );
    expect(screen.getByText('内容管理员')).toBeInTheDocument();
    expect(screen.getByText('本地只读锁')).toBeInTheDocument();

    rerender(
      <DriveRoleBadge
        role={makeDriveRole({ role: 'manager', can_trash_move: true })}
        readOnlyLock={false}
      />
    );
    expect(screen.getByText('管理员')).toBeInTheDocument();
    expect(screen.getByText('可写入')).toBeInTheDocument();

    rerender(
      <DriveRoleBadge
        role={makeDriveRole({ role: 'viewer', can_trash_move: false })}
        readOnlyLock={true}
      />
    );
    expect(screen.getByText('查看者')).toBeInTheDocument();
    expect(screen.getByText('只读锁')).toBeInTheDocument();

    rerender(<DriveRoleBadge role={undefined} readOnlyLock={false} />);
    expect(screen.getByText('未检测')).toBeInTheDocument();
    expect(screen.queryByText('可写入')).not.toBeInTheDocument();
    expect(screen.queryByText('只读锁')).not.toBeInTheDocument();
  });
});
