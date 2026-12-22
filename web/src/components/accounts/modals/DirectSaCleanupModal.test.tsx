import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SaCleanupReport } from '../../../types/accounts';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import {
  installFetchRouter,
  jsonResponse,
  makeAccount,
  makeDrive,
  makePool,
} from '../../../test/fixtures';
import { DirectSaCleanupModal } from './DirectSaCleanupModal';
import { getToasts } from '../../../stores/toastStore';

function makeCleanupReport(overrides: Partial<SaCleanupReport> = {}): SaCleanupReport {
  return {
    dry_run: true,
    cancelled: false,
    duration_ms: 42,
    total_matched: 2,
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
    local_sas_matched: 1,
    local_sas_deleted: 0,
    local_sas: [],
    pool_will_delete: false,
    pool_deleted: false,
    unbound_drives: [],
    steps: [{ stage: 'scan', ok: true, message: '演练扫描完成' }],
    errors: [],
    ...overrides,
  };
}

function renderModal(overrides: Partial<React.ComponentProps<typeof DirectSaCleanupModal>> = {}) {
  const oauthAdmin = makeAccount({
    id: 'acc-admin',
    name: 'Drive Admin',
    email: 'admin@example.com',
    auth_type: 'oauth',
    read_only_lock: false,
    oauth_scopes:
      'https://www.googleapis.com/auth/drive https://www.googleapis.com/auth/cloud-platform',
  });
  const sa1 = makeAccount({
    id: 'sa-1',
    name: 'SA 01',
    email: 'sa-01@proj.iam.gserviceaccount.com',
    auth_type: 'service_account',
  });
  const sa2 = makeAccount({
    id: 'sa-2',
    name: 'SA 02',
    email: 'sa-02@proj.iam.gserviceaccount.com',
    auth_type: 'service_account',
  });
  const pool = makePool({ id: 'pool-1', name: '主力池', account_ids: ['sa-1'] });
  const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Media Drive', is_team_drive: true });

  const onClose = vi.fn();
  const onCleaned = vi.fn().mockResolvedValue(undefined);

  const view = render(
    <ConfirmProvider>
      <DirectSaCleanupModal
        selectedSas={[sa1, sa2]}
        accounts={[oauthAdmin, sa1, sa2]}
        pools={[pool]}
        drives={[drive]}
        onClose={onClose}
        onCleaned={onCleaned}
        {...overrides}
      />
    </ConfirmProvider>
  );

  return { ...view, onClose, onCleaned };
}

describe('DirectSaCleanupModal', () => {
  it('runs Dry-Run preview, confirms execute cleanup, and locks pool/group deletion off', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'GET /api/sa-provision/free-groups': () => [],
      'POST /api/sa-provision/cleanup': (req) => {
        if (req.body.dry_run) {
          return makeCleanupReport({ dry_run: true, total_matched: 2 });
        }
        return makeCleanupReport({
          dry_run: false,
          total_matched: 2,
          total_executed: 2,
          drive_revoked: 1,
          org_group_members_removed: 0,
          gcp_sas_deleted: 1,
          local_sas_deleted: 2,
        });
      },
    });
    const { onCleaned } = renderModal();

    expect(screen.getByRole('dialog')).toHaveAttribute('aria-modal', 'true');
    expect(
      screen.getByRole('heading', { name: 'SA 单/多选联动清理流（已选 2 个 SA · 无需建号池）' })
    ).toBeInTheDocument();
    expect(screen.getByText(/将同步从号池「主力池」自动移出/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /确认执行清理/ })).not.toBeInTheDocument();

    // Step 1: Dry-Run preview
    await user.click(screen.getByRole('button', { name: /演练预览/ }));

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /确认执行清理/ })).toBeInTheDocument();
    });

    const previewCall = calls.find((c) => c.url === '/api/sa-provision/cleanup');
    expect(previewCall?.body).toMatchObject({
      dry_run: true,
      pool_id: '',
      account_ids: ['sa-1', 'sa-2'],
      delete_org_group: false,
      delete_pool: false,
    });

    // Step 2: Cancel confirmation -> no execute call
    await user.click(screen.getByRole('button', { name: /确认执行清理/ }));
    expect(screen.getByText(/确认对所选 2 个 SA 执行联动清理/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(calls.filter((c) => c.url === '/api/sa-provision/cleanup')).toHaveLength(1);

    // Step 2: Confirm execute -> executes cleanup
    await user.click(screen.getByRole('button', { name: /确认执行清理/ }));
    await user.click(screen.getByRole('button', { name: '确认清理' }));

    await waitFor(() => {
      expect(onCleaned).toHaveBeenCalledTimes(1);
    });
    const execCalls = calls.filter((c) => c.url === '/api/sa-provision/cleanup');
    expect(execCalls).toHaveLength(2);
    expect(execCalls[1].body).toMatchObject({
      dry_run: false,
      delete_org_group: false,
      delete_pool: false,
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'success',
        text: '联动清理完成：收回共享盘 1、移出群组 0、删 GCP SA 1、删本地 SA 2',
      })
    );
  });

  it('reports preview API errors and supports closing when idle', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'GET /api/sa-provision/free-groups': () => [],
      'POST /api/sa-provision/cleanup': () =>
        jsonResponse({ error: 'drive admin token expired' }, 500),
    });
    const { onClose } = renderModal();

    await user.click(screen.getByRole('button', { name: /演练预览/ }));

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'error',
          text: expect.stringContaining('drive admin token expired'),
        })
      );
    });
    expect(screen.queryByRole('button', { name: /确认执行清理/ })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '关闭' }));
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it('disables buttons and blocks closing while preview request is in flight', async () => {
    const user = userEvent.setup();
    let resolvePreview!: (val: SaCleanupReport) => void;
    installFetchRouter({
      'GET /api/sa-provision/free-groups': () => [],
      'POST /api/sa-provision/cleanup': () =>
        new Promise<SaCleanupReport>((resolve) => {
          resolvePreview = resolve;
        }),
    });
    const { onClose } = renderModal();

    await user.click(screen.getByRole('button', { name: /演练预览/ }));

    await waitFor(() => {
      expect(screen.getByRole('button', { name: '关闭' })).toBeDisabled();
    });
    expect(screen.getByRole('button', { name: /演练预览/ })).toBeDisabled();

    await user.click(screen.getByRole('button', { name: '关闭弹窗' }));
    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();

    resolvePreview(makeCleanupReport({ dry_run: true }));
    await waitFor(() => {
      expect(screen.getByRole('button', { name: '关闭' })).toBeEnabled();
    });
  });
});
