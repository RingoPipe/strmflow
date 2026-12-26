import { describe, expect, it } from 'vitest';
import type { AccountDriveRole } from '../../types/accounts';
import { driveRoleMeta, formatDriveRoleBadge, normalizeDriveRole } from './driveRoleHelpers';

function makeRole(overrides: Partial<AccountDriveRole> = {}): AccountDriveRole {
  return {
    account_id: 'acc-1',
    drive_id: 'drv-1',
    role: 'viewer',
    can_read: true,
    can_upload: false,
    can_trash_move: false,
    checked_at: '',
    error: '',
    ...overrides,
  };
}

describe('driveRoleHelpers', () => {
  describe('normalizeDriveRole', () => {
    it('normalizes canonical roles and Google Drive API aliases', () => {
      expect(normalizeDriveRole('manager')).toBe('manager');
      expect(normalizeDriveRole('organizer')).toBe('manager');
      expect(normalizeDriveRole('content_manager')).toBe('content_manager');
      expect(normalizeDriveRole('fileOrganizer')).toBe('content_manager');
      expect(normalizeDriveRole('contributor')).toBe('contributor');
      expect(normalizeDriveRole('writer')).toBe('contributor');
      expect(normalizeDriveRole('commenter')).toBe('commenter');
      expect(normalizeDriveRole('viewer')).toBe('viewer');
      expect(normalizeDriveRole('reader')).toBe('viewer');
      expect(normalizeDriveRole('no_access')).toBe('no_access');
      expect(normalizeDriveRole('error')).toBe('error');
    });

    it('trims whitespace and maps empty, nullish, or unrecognized values to unknown', () => {
      expect(normalizeDriveRole('  organizer  ')).toBe('manager');
      expect(normalizeDriveRole('  reader\t')).toBe('viewer');
      expect(normalizeDriveRole('')).toBe('unknown');
      expect(normalizeDriveRole('   ')).toBe('unknown');
      expect(normalizeDriveRole(null)).toBe('unknown');
      expect(normalizeDriveRole(undefined)).toBe('unknown');
      expect(normalizeDriveRole('super_admin')).toBe('unknown');
    });
  });

  describe('driveRoleMeta', () => {
    it('returns unchecked metadata when role is undefined', () => {
      const meta = driveRoleMeta(undefined);
      expect(meta.label).toBe('未检测');
      expect(meta.cls).toContain('text-ink-muted');
      expect(meta.title).toContain('尚未检测');
    });

    it('formats metadata for every recognized role both with and without checked_at', () => {
      const checkedAt = '2026-05-01T10:00:00Z';
      const cases: Array<{ role: string; expectedLabel: string; titleSnippet: string }> = [
        { role: 'organizer', expectedLabel: '管理员', titleSnippet: '完全读写/管理/去重' },
        { role: 'fileOrganizer', expectedLabel: '内容管理员', titleSnippet: '移动/回收去重' },
        { role: 'writer', expectedLabel: '贡献者', titleSnippet: '不能移动或回收去重' },
        { role: 'commenter', expectedLabel: '评论者', titleSnippet: '评论者（只读）' },
        { role: 'reader', expectedLabel: '查看者', titleSnippet: '全量拉树' },
      ];

      for (const item of cases) {
        const withoutTs = driveRoleMeta(makeRole({ role: item.role, checked_at: '' }));
        expect(withoutTs.label).toBe(item.expectedLabel);
        expect(withoutTs.title).toContain(item.titleSnippet);
        expect(withoutTs.title).not.toContain('检测于');

        const withTs = driveRoleMeta(makeRole({ role: item.role, checked_at: checkedAt }));
        expect(withTs.label).toBe(item.expectedLabel);
        expect(withTs.title).toContain('检测于');
      }
    });

    it('handles no_access and error/unknown roles with custom or default error messages', () => {
      const noAccessDefault = driveRoleMeta(makeRole({ role: 'no_access', error: '' }));
      expect(noAccessDefault.label).toBe('无权限');
      expect(noAccessDefault.cls).toContain('text-ink-danger');
      expect(noAccessDefault.title).toBe('该账号未加入此共享盘或无访问权限');

      const noAccessCustom = driveRoleMeta(
        makeRole({ role: 'no_access', error: '403 insufficientFilePermissions' })
      );
      expect(noAccessCustom.title).toBe('403 insufficientFilePermissions');

      const errorDefault = driveRoleMeta(makeRole({ role: 'error', error: '' }));
      expect(errorDefault.label).toBe('检测失败');
      expect(errorDefault.cls).toContain('text-ink-warning');
      expect(errorDefault.title).toBe('权限探测请求异常');

      const unknownCustom = driveRoleMeta(makeRole({ role: 'unexpected', error: 'timeout' }));
      expect(unknownCustom.label).toBe('检测失败');
      expect(unknownCustom.title).toBe('timeout');
    });

    it('omits timestamp suffix when checked_at is an invalid date string', () => {
      const meta = driveRoleMeta(makeRole({ role: 'viewer', checked_at: 'not-a-valid-date' }));
      expect(meta.label).toBe('查看者');
      expect(meta.title).not.toContain('检测于');
      expect(meta.title).not.toContain('Invalid Date');
    });
  });

  describe('formatDriveRoleBadge', () => {
    it('returns badge label and classes for every canonical role and fallback', () => {
      expect(formatDriveRoleBadge('manager').label).toBe('管理员');
      expect(formatDriveRoleBadge('organizer').label).toBe('管理员');
      expect(formatDriveRoleBadge('content_manager').label).toBe('内容管理员');
      expect(formatDriveRoleBadge('contributor').label).toBe('贡献者');
      expect(formatDriveRoleBadge('commenter').label).toBe('评论者');
      expect(formatDriveRoleBadge('viewer').label).toBe('查看者');
      expect(formatDriveRoleBadge('no_access')).toEqual({
        label: '无权限',
        cls: 'border border-border-danger bg-surface-danger text-ink-danger',
      });
      expect(formatDriveRoleBadge('error')).toEqual({
        label: '探测异常',
        cls: 'border border-border-warning bg-surface-warning text-ink-warning',
      });
      expect(formatDriveRoleBadge(undefined)).toEqual({
        label: '未探测',
        cls: 'border border-border-subtle bg-surface-subtle text-ink-muted',
      });
      expect(formatDriveRoleBadge('unrecognized').label).toBe('未探测');
    });
  });
});
