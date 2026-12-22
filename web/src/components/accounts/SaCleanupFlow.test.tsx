import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../api/accounts';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { SaCleanupFlow } from './SaCleanupFlow';
import { makeAccount, makeDrive, makePool } from '../../test/fixtures';
import type { SaCleanupReport } from '../../types';

function makeCleanupReport(overrides: Partial<SaCleanupReport> = {}): SaCleanupReport {
  return {
    dry_run: true,
    cancelled: false,
    duration_ms: 42,
    total_matched: 1,
    total_executed: 0,
    drive_matched: 1,
    drive_revoked: 0,
    drive_items: [],
    is_free_google_group: false,
    free_group_manage_url: '',
    org_group_email: '',
    org_group_members_matched: 0,
    org_group_members_removed: 0,
    org_group_members: [],
    org_group_will_delete: false,
    org_group_deleted: false,
    gcp_sas_matched: 0,
    gcp_sas_deleted: 0,
    gcp_sas: [],
    local_sas_matched: 0,
    local_sas_deleted: 0,
    local_sas: [],
    pool_will_delete: false,
    pool_deleted: false,
    unbound_drives: [],
    steps: [{ stage: 'drive_perms', ok: true, message: '[预演] 将收回 1 条共享盘权限' }],
    errors: [],
    ...overrides,
  };
}

const adminAccount = makeAccount({
  id: 'acc-admin',
  name: 'Drive Admin',
  email: 'admin@example.com',
  auth_type: 'oauth',
  oauth_scopes:
    'https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/admin.directory.group',
});

const saAccount = makeAccount({
  id: 'sa-1',
  name: 'sf-sa-01',
  email: 'sf-sa-01@proj-1.iam.gserviceaccount.com',
  auth_type: 'service_account',
  sa_project_id: 'proj-1',
});

const sharedDrive = makeDrive({
  drive_id: 'drv-1',
  drive_name: 'Team Media',
  is_team_drive: true,
});

const pool = makePool({
  id: 'pool-1',
  name: 'Main SA Pool',
  account_ids: ['sa-1'],
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('SaCleanupFlow error handling and scroll timer cleanup', () => {
  it('surfaces api.listFreeGroups rejection via notify and inline warning', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    vi.spyOn(accountsApi, 'listFreeGroups').mockRejectedValueOnce(
      new Error('Free group API unavailable')
    );

    render(
      <ConfirmProvider>
        <SaCleanupFlow
          targetMode="direct_sas"
          selectedSas={[saAccount]}
          accounts={[adminAccount, saAccount]}
          pools={[pool]}
          drives={[sharedDrive]}
          onCleaned={vi.fn().mockResolvedValue(undefined)}
          notify={notify}
        />
      </ConfirmProvider>
    );

    await waitFor(() => {
      expect(notify).toHaveBeenCalledWith('error', 'Free group API unavailable');
    });

    // Enable stage 2 to verify inline warning is visible
    await user.click(screen.getByText(/从群组移出所选 SA/));
    expect(await screen.findByRole('alert')).toHaveTextContent(/Free group API unavailable/);
  });

  it('ignores stale api.listFreeGroups rejections after unmount', async () => {
    const notify = vi.fn();
    let rejectPending!: (reason?: unknown) => void;
    vi.spyOn(accountsApi, 'listFreeGroups').mockImplementationOnce(
      () =>
        new Promise((_resolve, reject) => {
          rejectPending = reject;
        })
    );

    const { unmount } = render(
      <ConfirmProvider>
        <SaCleanupFlow
          targetMode="direct_sas"
          selectedSas={[saAccount]}
          accounts={[adminAccount, saAccount]}
          pools={[pool]}
          drives={[sharedDrive]}
          onCleaned={vi.fn().mockResolvedValue(undefined)}
          notify={notify}
        />
      </ConfirmProvider>
    );

    unmount();

    await act(async () => {
      rejectPending(new Error('Late failure after unmount'));
      await Promise.resolve();
    });

    expect(notify).not.toHaveBeenCalled();
  });

  it('cancels the 60ms scroll timeout on unmount after runPoolCleanup', async () => {
    vi.useFakeTimers();
    const notify = vi.fn();
    vi.spyOn(accountsApi, 'cleanupSaProvision').mockResolvedValueOnce(makeCleanupReport());
    const clearTimeoutSpy = vi.spyOn(window, 'clearTimeout');
    const scrollIntoViewSpy = vi.fn();
    const originalScrollIntoView = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = scrollIntoViewSpy;

    try {
      const { unmount } = render(
        <ConfirmProvider>
          <SaCleanupFlow
            targetMode="pool"
            pool={pool}
            accounts={[adminAccount, saAccount]}
            drives={[sharedDrive]}
            onCleaned={vi.fn().mockResolvedValue(undefined)}
            notify={notify}
          />
        </ConfirmProvider>
      );

      fireEvent.click(screen.getByRole('button', { name: /演练预览 \(Dry-Run\)/ }));
      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(screen.getByText(/\[预演\] 将收回 1 条共享盘权限/)).toBeInTheDocument();

      clearTimeoutSpy.mockClear();
      unmount();
      expect(clearTimeoutSpy).toHaveBeenCalled();

      vi.advanceTimersByTime(90);
      expect(scrollIntoViewSpy).not.toHaveBeenCalled();
    } finally {
      Element.prototype.scrollIntoView = originalScrollIntoView;
    }
  });

  it('does not throw when scrollIntoView is missing on the result element', async () => {
    const notify = vi.fn();
    vi.spyOn(accountsApi, 'cleanupSaProvision').mockResolvedValueOnce(makeCleanupReport());
    const originalScrollIntoView = Element.prototype.scrollIntoView;
    // Simulate jsdom/environments where scrollIntoView is undefined
    (Element.prototype as unknown as { scrollIntoView?: unknown }).scrollIntoView = undefined;

    try {
      const user = userEvent.setup();
      render(
        <ConfirmProvider>
          <SaCleanupFlow
            targetMode="pool"
            pool={pool}
            accounts={[adminAccount, saAccount]}
            drives={[sharedDrive]}
            onCleaned={vi.fn().mockResolvedValue(undefined)}
            notify={notify}
          />
        </ConfirmProvider>
      );

      await user.click(screen.getByRole('button', { name: /演练预览 \(Dry-Run\)/ }));
      await screen.findByText(/\[预演\] 将收回 1 条共享盘权限/);

      // Wait past 60ms; guard should prevent TypeError
      await new Promise((r) => setTimeout(r, 90));
      expect(notify).toHaveBeenCalledWith('info', expect.stringContaining('Dry-Run 预览完成'));
    } finally {
      Element.prototype.scrollIntoView = originalScrollIntoView;
    }
  });
});
