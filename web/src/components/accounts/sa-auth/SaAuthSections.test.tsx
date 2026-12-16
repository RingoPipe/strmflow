import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeDrive } from '../../../test/fixtures';
import type { DriveAdminCheckItem } from '../../../types';
import { TooltipProvider } from '../../UiPrimitives';
import { AuthModeSelector } from './AuthModeSelector';
import { DriveAuthorizationSection } from './DriveAuthorizationSection';
import { DriveCheckStatusBadge } from './DriveCheckStatusBadge';
import { FreeGroupAuthSection } from './FreeGroupAuthSection';
import { ManualDriveGrantNotice } from './ManualDriveGrantNotice';
import { OrgGroupAuthSection } from './OrgGroupAuthSection';
import { parseFreeGroupEmail } from './saAuthHelpers';

const accounts = [
  makeAccount({
    id: 'acc-org',
    name: 'Workspace Admin',
    email: 'org@example.com',
    oauth_scopes:
      'https://www.googleapis.com/auth/admin.directory.group https://www.googleapis.com/auth/drive',
  }),
  makeAccount({
    id: 'acc-drive',
    name: 'Drive Admin',
    email: 'drive@example.com',
    oauth_scopes: 'https://www.googleapis.com/auth/drive',
  }),
];

const drives = [
  makeDrive({ drive_id: 'drv-1', drive_name: 'Movies HD', is_team_drive: true }),
  makeDrive({ drive_id: 'drv-2', drive_name: 'TV Series', is_team_drive: true }),
];

function makeDriveCheck(overrides: Partial<DriveAdminCheckItem> = {}): DriveAdminCheckItem {
  return {
    drive_id: 'drv-1',
    drive_name: 'Movies HD',
    can_manage_members: true,
    domain_users_only: false,
    total_members: 120,
    group_members: 2,
    direct_sa_members: 10,
    remaining_slots: 480,
    already_present_count: 0,
    error: '',
    ...overrides,
  };
}

describe('SaAuthSections', () => {
  describe('AuthModeSelector', () => {
    it('renders pool_modal mode buttons and wizard accessible radiogroup', async () => {
      const user = userEvent.setup();
      const onAuthModeChange = vi.fn();

      const { rerender } = render(
        <TooltipProvider>
          <AuthModeSelector
            variant="pool_modal"
            authMode="org_group"
            onAuthModeChange={onAuthModeChange}
          />
        </TooltipProvider>
      );

      expect(screen.getByRole('button', { name: '模式 1 · 域名组织群组 API' })).toHaveClass(
        'border-ink-primary',
        'text-ink-primary'
      );
      await user.click(screen.getByRole('button', { name: '模式 2 · 免费群组 (@googlegroups)' }));
      expect(onAuthModeChange).toHaveBeenCalledWith('free_group');

      rerender(
        <TooltipProvider>
          <AuthModeSelector
            variant="wizard"
            authMode="free_group"
            onAuthModeChange={onAuthModeChange}
          />
        </TooltipProvider>
      );

      expect(screen.getByRole('radiogroup', { name: '共享盘授权方式' })).toBeInTheDocument();
      expect(screen.getByRole('radio', { name: '免费 Google 群组' })).toBeChecked();

      await user.click(screen.getByRole('radio', { name: '仅建号不授权' }));
      expect(onAuthModeChange).toHaveBeenLastCalledWith('generate_only');
    });
  });

  describe('DriveCheckStatusBadge & ManualDriveGrantNotice', () => {
    it('renders error, non-admin, warning (>550), and ok (<=550) badge states', () => {
      const { rerender } = render(
        <DriveCheckStatusBadge check={makeDriveCheck({ error: '403 Forbidden' })} />
      );
      expect(screen.getByText('检测失败')).toHaveClass('text-ink-danger');

      rerender(<DriveCheckStatusBadge check={makeDriveCheck({ can_manage_members: false })} />);
      expect(screen.getByText('非管理员').parentElement).toHaveClass('text-ink-danger');

      rerender(<DriveCheckStatusBadge check={makeDriveCheck({ total_members: 575 })} />);
      expect(screen.getByText('· 575/600').parentElement).toHaveClass('text-ink-warning');

      rerender(<DriveCheckStatusBadge check={makeDriveCheck({ total_members: 120 })} />);
      expect(screen.getByText('· 120/600').parentElement).toHaveClass('text-ink-success');
    });

    it('renders manual drive grant notice copy', () => {
      render(<ManualDriveGrantNotice />);
      expect(screen.getByText(/未选共享盘管理员时跳过自动授权/)).toBeInTheDocument();
    });
  });

  describe('OrgGroupAuthSection', () => {
    it('supports pool_modal group loading/chips and wizard group name + Switch', async () => {
      const user = userEvent.setup();
      const onOrgGroupAccountIdChange = vi.fn();
      const onGroupEmailChange = vi.fn();
      const onGroupNameChange = vi.fn();
      const onCreateGroupIfMissingChange = vi.fn();
      const onClearOrgGroups = vi.fn();
      const onLoadOrgGroups = vi.fn().mockResolvedValue(undefined);

      const { rerender } = render(
        <TooltipProvider>
          <OrgGroupAuthSection
            variant="pool_modal"
            oauthAccounts={accounts}
            orgGroupAccountId=""
            onOrgGroupAccountIdChange={onOrgGroupAccountIdChange}
            groupEmail=""
            onGroupEmailChange={onGroupEmailChange}
            trimmedGroupEmail=""
            groupName="SA Pool"
            createGroupIfMissing={true}
            orgGroups={[{ email: 'sa-a@example.com', name: 'SA A', direct_members_count: 8 }]}
            loadingOrgGroups={false}
            onClearOrgGroups={onClearOrgGroups}
            onLoadOrgGroups={onLoadOrgGroups}
          />
        </TooltipProvider>
      );

      expect(screen.getByRole('button', { name: '读取已有群组' })).toBeDisabled();

      await user.selectOptions(screen.getByRole('combobox'), 'acc-org');
      expect(onOrgGroupAccountIdChange).toHaveBeenCalledWith('acc-org');
      expect(onClearOrgGroups).toHaveBeenCalledTimes(1);

      await user.click(screen.getByRole('button', { name: 'sa-a@example.com (8人)' }));
      expect(onGroupEmailChange).toHaveBeenCalledWith('sa-a@example.com');

      rerender(
        <TooltipProvider>
          <OrgGroupAuthSection
            variant="wizard"
            oauthAccounts={accounts}
            orgGroupAccountId="acc-org"
            onOrgGroupAccountIdChange={onOrgGroupAccountIdChange}
            groupEmail="sa@example.com"
            onGroupEmailChange={onGroupEmailChange}
            trimmedGroupEmail="sa@example.com"
            groupName="SA Pool"
            onGroupNameChange={onGroupNameChange}
            createGroupIfMissing={true}
            onCreateGroupIfMissingChange={onCreateGroupIfMissingChange}
            orgGroups={[]}
            loadingOrgGroups={false}
            onClearOrgGroups={onClearOrgGroups}
            onLoadOrgGroups={onLoadOrgGroups}
          />
        </TooltipProvider>
      );

      await user.type(screen.getByPlaceholderText('群组显示名（新建时使用）'), '2');
      expect(onGroupNameChange).toHaveBeenCalledWith('SA Pool2');

      const switchBtn = screen.getByRole('switch');
      await user.click(switchBtn);
      expect(onCreateGroupIfMissingChange).toHaveBeenCalledWith(false);
    });
  });

  describe('FreeGroupAuthSection', () => {
    it('renders pool_modal simple input and wizard scan button, external link, and candidate chips', async () => {
      const user = userEvent.setup();
      const onGroupEmailChange = vi.fn();
      const onScanFreeGroups = vi.fn().mockResolvedValue(undefined);

      const { rerender } = render(
        <TooltipProvider>
          <FreeGroupAuthSection
            variant="pool_modal"
            groupEmail=""
            onGroupEmailChange={onGroupEmailChange}
            freeGroupInfo={parseFreeGroupEmail('')}
            freeGroups={[]}
            loadingFreeGroups={false}
            scanAdminId=""
            onScanFreeGroups={onScanFreeGroups}
          />
        </TooltipProvider>
      );

      expect(screen.getByPlaceholderText('your-group@googlegroups.com')).toBeInTheDocument();

      rerender(
        <TooltipProvider>
          <FreeGroupAuthSection
            variant="wizard"
            groupEmail="pool@googlegroups.com"
            onGroupEmailChange={onGroupEmailChange}
            freeGroupInfo={parseFreeGroupEmail('pool@googlegroups.com')}
            freeGroups={[
              {
                email: 'pool@googlegroups.com',
                drive_names: ['Movies HD'],
                source: 'drive_scan',
                manage_url: 'https://groups.google.com/g/pool/members',
              },
            ]}
            loadingFreeGroups={false}
            scanAdminId="acc-drive"
            onScanFreeGroups={onScanFreeGroups}
          />
        </TooltipProvider>
      );

      await user.click(screen.getByRole('button', { name: '从共享盘反查已有群' }));
      expect(onScanFreeGroups).toHaveBeenCalledWith('acc-drive', true);

      const link = screen.getByRole('link', { name: '打开该群成员页' });
      expect(link).toHaveAttribute('href', 'https://groups.google.com/g/pool/members');
    });
  });

  describe('DriveAuthorizationSection & accessibility', () => {
    it('conditionally reveals role & target drives in pool_modal and wizard variants and passes axe-core', async () => {
      const user = userEvent.setup();
      const onDriveRoleChange = vi.fn();
      const onToggleDrive = vi.fn();
      const onCheckDrives = vi.fn().mockResolvedValue(undefined);
      const onClearDriveChecks = vi.fn();

      const { rerender } = render(
        <TooltipProvider>
          <DriveAuthorizationSection
            variant="pool_modal"
            authMode="free_group"
            oauthAccounts={accounts}
            teamDrives={drives}
            driveAdminAccountId=""
            onDriveAdminAccountIdChange={vi.fn()}
            driveRole="reader"
            onDriveRoleChange={onDriveRoleChange}
            selectedDriveIds={['drv-1']}
            onToggleDrive={onToggleDrive}
            driveCheckMap={new Map()}
            checkingDrives={false}
            onCheckDrives={onCheckDrives}
            onClearDriveChecks={onClearDriveChecks}
          />
        </TooltipProvider>
      );

      // Role & drives hidden when free_group and no driveAdminAccountId
      expect(screen.queryByText('目标共享盘')).not.toBeInTheDocument();

      const checkMap = new Map<string, DriveAdminCheckItem>([
        ['drv-1', makeDriveCheck({ drive_id: 'drv-1', total_members: 180, remaining_slots: 420 })],
      ]);

      const { container } = render(
        <TooltipProvider>
          <main>
            <h1>共享盘授权</h1>
            <DriveAuthorizationSection
              variant="wizard"
              authMode="direct_sa"
              oauthAccounts={accounts}
              teamDrives={drives}
              driveAdminAccountId="acc-drive"
              onDriveAdminAccountIdChange={vi.fn()}
              driveRole="reader"
              onDriveRoleChange={onDriveRoleChange}
              selectedDriveIds={['drv-1']}
              onToggleDrive={onToggleDrive}
              driveCheckMap={checkMap}
              checkingDrives={false}
              onCheckDrives={onCheckDrives}
              onClearDriveChecks={onClearDriveChecks}
            />
          </main>
        </TooltipProvider>
      );

      expect(screen.getByText(/剩 420 名额/)).toBeInTheDocument();
      await user.click(
        screen.getByRole('button', { name: '内容管理员 (Content Manager · 可去重/回传)' })
      );
      expect(onDriveRoleChange).toHaveBeenCalledWith('fileOrganizer');

      await user.click(screen.getByLabelText(/TV Series/));
      expect(onToggleDrive).toHaveBeenCalledWith('drv-2');

      const results = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(results.violations).toEqual([]);

      rerender(
        <TooltipProvider>
          <DriveAuthorizationSection
            variant="wizard"
            authMode="org_group"
            oauthAccounts={accounts}
            teamDrives={drives}
            driveAdminAccountId=""
            onDriveAdminAccountIdChange={vi.fn()}
            driveRole="reader"
            onDriveRoleChange={onDriveRoleChange}
            selectedDriveIds={[]}
            onToggleDrive={onToggleDrive}
            driveCheckMap={new Map()}
            checkingDrives={false}
            onCheckDrives={onCheckDrives}
            onClearDriveChecks={onClearDriveChecks}
          />
        </TooltipProvider>
      );

      expect(screen.getByText(/未选共享盘管理员时跳过自动授权/)).toBeInTheDocument();
    });
  });
});
