import { render, renderHook, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeDrive } from '../../../test/fixtures';
import type { DriveAdminCheckItem } from '../../../types/accounts';
import { TooltipProvider } from '../../ui/Tooltip';
import { AuthModeSelector } from './AuthModeSelector';
import { DriveAuthorizationSection } from './DriveAuthorizationSection';
import { DriveCheckStatusBadge } from './DriveCheckStatusBadge';
import { FreeGroupAuthSection } from './FreeGroupAuthSection';
import { ManualDriveGrantNotice } from './ManualDriveGrantNotice';
import { OrgGroupAuthSection } from './OrgGroupAuthSection';
import { SaAuthProvider } from './SaAuthProvider';
import { useSaAuthContext, type SaAuthContextValue } from './saAuthContext';
import { parseFreeGroupEmail } from './saAuthHelpers';
import type { SaAuthFormValue } from './types';
import type { SaAuthModeState } from './useSaAuthModeState';

function makeSaAuthCtx(
  overrides: {
    variant?: SaAuthContextValue['variant'];
    value?: Partial<SaAuthFormValue>;
    onChange?: SaAuthContextValue['onChange'];
    state?: Partial<SaAuthModeState>;
  } = {}
): SaAuthContextValue {
  const value: SaAuthFormValue = {
    authMode: 'org_group',
    orgGroupAccountId: '',
    groupEmail: '',
    groupName: 'SA Pool',
    createGroupIfMissing: true,
    driveAdminAccountId: '',
    driveRole: 'reader',
    selectedDriveIds: [],
    ...overrides.value,
  };
  const variant = overrides.variant ?? 'pool_modal';
  const state: SaAuthModeState = {
    isWizard: variant === 'wizard',
    orgGroups: [],
    loadingOrgGroups: false,
    clearOrgGroups: vi.fn(),
    handleLoadOrgGroups: vi.fn().mockResolvedValue(undefined),
    freeGroups: [],
    loadingFreeGroups: false,
    handleLoadFreeGroups: vi.fn().mockResolvedValue(undefined),
    driveChecks: [],
    checkingDrives: false,
    clearDriveChecks: vi.fn(),
    handleCheckDrives: vi.fn().mockResolvedValue(undefined),
    driveCheckMap: new Map(),
    toggleDrive: vi.fn(),
    freeGroupInfo: parseFreeGroupEmail(value.groupEmail),
    scanAdminId: '',
    ...overrides.state,
  };
  return {
    variant,
    oauthAccounts: accounts,
    teamDrives: drives,
    value,
    onChange: overrides.onChange ?? vi.fn(),
    fieldErrors: {},
    state,
  };
}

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
      const onChange = vi.fn();

      const { rerender } = render(
        <TooltipProvider>
          <SaAuthProvider
            value={makeSaAuthCtx({
              variant: 'pool_modal',
              value: { authMode: 'org_group' },
              onChange,
            })}
          >
            <AuthModeSelector />
          </SaAuthProvider>
        </TooltipProvider>
      );

      expect(screen.getByRole('button', { name: '模式 1 · 域名组织群组 API' })).toHaveClass(
        'border-ink-primary',
        'text-ink-primary'
      );
      await user.click(screen.getByRole('button', { name: '模式 2 · 免费群组 (@googlegroups)' }));
      expect(onChange).toHaveBeenCalledWith({ authMode: 'free_group' });

      rerender(
        <TooltipProvider>
          <SaAuthProvider
            value={makeSaAuthCtx({
              variant: 'wizard',
              value: { authMode: 'free_group' },
              onChange,
            })}
          >
            <AuthModeSelector />
          </SaAuthProvider>
        </TooltipProvider>
      );

      expect(screen.getByRole('radiogroup', { name: '共享盘授权方式' })).toBeInTheDocument();
      expect(screen.getByRole('radio', { name: '免费 Google 群组' })).toBeChecked();

      await user.click(screen.getByRole('radio', { name: '仅建号不授权' }));
      expect(onChange).toHaveBeenLastCalledWith({ authMode: 'generate_only' });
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
      const onChange = vi.fn();
      const onClearOrgGroups = vi.fn();
      const onLoadOrgGroups = vi.fn().mockResolvedValue(undefined);

      const { rerender } = render(
        <TooltipProvider>
          <SaAuthProvider
            value={makeSaAuthCtx({
              variant: 'pool_modal',
              value: {
                orgGroupAccountId: '',
                groupEmail: '',
                groupName: 'SA Pool',
                createGroupIfMissing: true,
              },
              onChange,
              state: {
                orgGroups: [{ email: 'sa-a@example.com', name: 'SA A', direct_members_count: 8 }],
                loadingOrgGroups: false,
                clearOrgGroups: onClearOrgGroups,
                handleLoadOrgGroups: onLoadOrgGroups,
              },
            })}
          >
            <OrgGroupAuthSection />
          </SaAuthProvider>
        </TooltipProvider>
      );

      expect(screen.getByRole('button', { name: '读取已有群组' })).toBeDisabled();

      await user.selectOptions(screen.getByRole('combobox'), 'acc-org');
      expect(onChange).toHaveBeenCalledWith({ orgGroupAccountId: 'acc-org' });
      expect(onClearOrgGroups).toHaveBeenCalledTimes(1);

      await user.click(screen.getByRole('button', { name: 'sa-a@example.com (8人)' }));
      expect(onChange).toHaveBeenCalledWith({ groupEmail: 'sa-a@example.com' });

      rerender(
        <TooltipProvider>
          <SaAuthProvider
            value={makeSaAuthCtx({
              variant: 'wizard',
              value: {
                orgGroupAccountId: 'acc-org',
                groupEmail: 'sa@example.com',
                groupName: 'SA Pool',
                createGroupIfMissing: true,
              },
              onChange,
              state: {
                orgGroups: [],
                loadingOrgGroups: false,
                clearOrgGroups: onClearOrgGroups,
                handleLoadOrgGroups: onLoadOrgGroups,
              },
            })}
          >
            <OrgGroupAuthSection />
          </SaAuthProvider>
        </TooltipProvider>
      );

      await user.type(screen.getByPlaceholderText('群组显示名（新建时使用）'), '2');
      expect(onChange).toHaveBeenCalledWith({ groupName: 'SA Pool2' });

      const switchBtn = screen.getByRole('switch');
      await user.click(switchBtn);
      expect(onChange).toHaveBeenCalledWith({ createGroupIfMissing: false });
    });
  });

  describe('FreeGroupAuthSection', () => {
    it('renders pool_modal simple input and wizard scan button, external link, and candidate chips', async () => {
      const user = userEvent.setup();
      const onChange = vi.fn();
      const onScanFreeGroups = vi.fn().mockResolvedValue(undefined);

      const { rerender } = render(
        <TooltipProvider>
          <SaAuthProvider
            value={makeSaAuthCtx({
              variant: 'pool_modal',
              value: { groupEmail: '' },
              onChange,
              state: {
                freeGroupInfo: parseFreeGroupEmail(''),
                freeGroups: [],
                loadingFreeGroups: false,
                scanAdminId: '',
                handleLoadFreeGroups: onScanFreeGroups,
              },
            })}
          >
            <FreeGroupAuthSection />
          </SaAuthProvider>
        </TooltipProvider>
      );

      const poolModalInput = screen.getByPlaceholderText('your-group@googlegroups.com');
      expect(poolModalInput).toBeInTheDocument();
      await user.type(poolModalInput, 'a');
      expect(onChange).toHaveBeenCalledWith({ groupEmail: 'a' });

      rerender(
        <TooltipProvider>
          <SaAuthProvider
            value={makeSaAuthCtx({
              variant: 'wizard',
              value: { groupEmail: 'pool@googlegroups.com' },
              onChange,
              state: {
                freeGroupInfo: parseFreeGroupEmail('pool@googlegroups.com'),
                freeGroups: [
                  {
                    email: 'pool@googlegroups.com',
                    drive_names: ['Movies HD'],
                    source: 'drive_scan',
                    manage_url: 'https://groups.google.com/g/pool/members',
                  },
                ],
                loadingFreeGroups: false,
                scanAdminId: 'acc-drive',
                handleLoadFreeGroups: onScanFreeGroups,
              },
            })}
          >
            <FreeGroupAuthSection />
          </SaAuthProvider>
        </TooltipProvider>
      );

      await user.type(screen.getByDisplayValue('pool@googlegroups.com'), 'x');
      expect(onChange).toHaveBeenCalledWith({ groupEmail: 'pool@googlegroups.comx' });

      await user.click(screen.getByRole('button', { name: /pool@googlegroups\.com/ }));
      expect(onChange).toHaveBeenCalledWith({ groupEmail: 'pool@googlegroups.com' });

      await user.click(screen.getByRole('button', { name: '从共享盘反查已有群' }));
      expect(onScanFreeGroups).toHaveBeenCalledWith('acc-drive', true);

      const link = screen.getByRole('link', { name: '打开该群成员页' });
      expect(link).toHaveAttribute('href', 'https://groups.google.com/g/pool/members');
    });
  });

  describe('DriveAuthorizationSection & accessibility', () => {
    it('conditionally reveals role & target drives in pool_modal and wizard variants and passes axe-core', async () => {
      const user = userEvent.setup();
      const onChange = vi.fn();
      const onToggleDrive = vi.fn();
      const onCheckDrives = vi.fn().mockResolvedValue(undefined);
      const onClearDriveChecks = vi.fn();

      const { rerender } = render(
        <TooltipProvider>
          <SaAuthProvider
            value={makeSaAuthCtx({
              variant: 'pool_modal',
              value: {
                authMode: 'free_group',
                driveAdminAccountId: '',
                driveRole: 'reader',
                selectedDriveIds: ['drv-1'],
              },
              onChange,
              state: {
                toggleDrive: onToggleDrive,
                driveCheckMap: new Map(),
                checkingDrives: false,
                handleCheckDrives: onCheckDrives,
                clearDriveChecks: onClearDriveChecks,
              },
            })}
          >
            <DriveAuthorizationSection />
          </SaAuthProvider>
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
            <SaAuthProvider
              value={makeSaAuthCtx({
                variant: 'wizard',
                value: {
                  authMode: 'direct_sa',
                  driveAdminAccountId: 'acc-drive',
                  driveRole: 'reader',
                  selectedDriveIds: ['drv-1'],
                },
                onChange,
                state: {
                  toggleDrive: onToggleDrive,
                  driveCheckMap: checkMap,
                  checkingDrives: false,
                  handleCheckDrives: onCheckDrives,
                  clearDriveChecks: onClearDriveChecks,
                },
              })}
            >
              <DriveAuthorizationSection />
            </SaAuthProvider>
          </main>
        </TooltipProvider>
      );

      expect(screen.getByText(/剩 420 名额/)).toBeInTheDocument();
      await user.click(
        screen.getByRole('button', { name: '内容管理员 (Content Manager · 可去重/回传)' })
      );
      expect(onChange).toHaveBeenCalledWith({ driveRole: 'fileOrganizer' });

      await user.click(screen.getByLabelText(/TV Series/));
      expect(onToggleDrive).toHaveBeenCalledWith('drv-2');

      const results = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(results.violations).toEqual([]);

      rerender(
        <TooltipProvider>
          <SaAuthProvider
            value={makeSaAuthCtx({
              variant: 'wizard',
              value: {
                authMode: 'org_group',
                driveAdminAccountId: '',
                driveRole: 'reader',
                selectedDriveIds: [],
              },
              onChange,
              state: {
                toggleDrive: onToggleDrive,
                driveCheckMap: new Map(),
                checkingDrives: false,
                handleCheckDrives: onCheckDrives,
                clearDriveChecks: onClearDriveChecks,
              },
            })}
          >
            <DriveAuthorizationSection />
          </SaAuthProvider>
        </TooltipProvider>
      );

      expect(screen.getByText(/未选共享盘管理员时跳过自动授权/)).toBeInTheDocument();
    });

    it('handles pool_modal admin select, drive toggle, and wizard checkingDrives loading state', async () => {
      const user = userEvent.setup();
      const onChange = vi.fn();
      const onToggleDrive = vi.fn();

      const { rerender } = render(
        <TooltipProvider>
          <SaAuthProvider
            value={makeSaAuthCtx({
              variant: 'pool_modal',
              value: {
                authMode: 'direct_sa',
                driveAdminAccountId: '',
                driveRole: 'reader',
                selectedDriveIds: ['drv-1'],
              },
              onChange,
              state: {
                toggleDrive: onToggleDrive,
              },
            })}
          >
            <DriveAuthorizationSection />
          </SaAuthProvider>
        </TooltipProvider>
      );

      const selects = screen.getAllByRole('combobox');
      await user.selectOptions(selects[0], 'acc-drive');
      expect(onChange).toHaveBeenCalledWith({ driveAdminAccountId: 'acc-drive' });

      await user.click(screen.getByLabelText('TV Series'));
      expect(onToggleDrive).toHaveBeenCalledWith('drv-2');

      rerender(
        <TooltipProvider>
          <SaAuthProvider
            value={makeSaAuthCtx({
              variant: 'wizard',
              value: {
                authMode: 'direct_sa',
                driveAdminAccountId: 'acc-drive',
                driveRole: 'reader',
                selectedDriveIds: ['drv-1'],
              },
              onChange,
              state: {
                checkingDrives: true,
              },
            })}
          >
            <DriveAuthorizationSection />
          </SaAuthProvider>
        </TooltipProvider>
      );

      expect(screen.getByRole('button', { name: '预检共享盘成员水位' })).toBeDisabled();
    });
  });

  it('throws when useSaAuthContext is called outside SaAuthProvider', () => {
    const errSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      expect(() => renderHook(() => useSaAuthContext())).toThrow(
        'useSaAuthContext must be used within SaAuthProvider'
      );
    } finally {
      errSpy.mockRestore();
    }
  });
});
