import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SaCleanupReport, SaProvisionRunReport } from '../../../types/accounts';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import {
  installFetchRouter,
  jsonResponse,
  makeAccount,
  makeDrive,
  makePool,
} from '../../../test/fixtures';
import { PoolAuthAndCleanupModal } from './PoolAuthAndCleanupModal';
import * as appDomainsStore from '../../../stores/appDomainsStore';
import { getToasts } from '../../../stores/toastStore';

function makeProvisionReport(overrides: Partial<SaProvisionRunReport> = {}): SaProvisionRunReport {
  return {
    project_id: 'my-gcp-project',
    pool_id: 'pool-1',
    auth_mode: 'direct_sa',
    created_sa_count: 0,
    created_sa_emails: [],
    target_sa_emails: ['sa-1@proj.iam.gserviceaccount.com', 'sa-2@proj.iam.gserviceaccount.com'],
    group_email: '',
    group_members_added: 0,
    group_members_skipped: 0,
    drive_perms_created: 2,
    drive_perms_updated: 1,
    drive_perms_skipped: 0,
    cancelled: false,
    duration_ms: 120,
    steps: [
      { stage: 'drive', ok: true, message: '已为共享盘添加 2 条权限' },
      { stage: 'cache', ok: true, message: '已刷新权限缓存' },
    ],
    errors: [],
    ...overrides,
  };
}

function makeCleanupReport(overrides: Partial<SaCleanupReport> = {}): SaCleanupReport {
  return {
    dry_run: true,
    cancelled: false,
    duration_ms: 60,
    total_matched: 3,
    total_executed: 0,
    drive_matched: 2,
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
    steps: [{ stage: 'scan', ok: true, message: '扫描完成' }],
    errors: [],
    ...overrides,
  };
}

function renderModal(
  overrides: Partial<React.ComponentProps<typeof PoolAuthAndCleanupModal>> = {}
) {
  const pool = makePool({ id: 'pool-1', name: '4K 影库并发池' });
  const driveAdmin = makeAccount({
    id: 'acc-drive-admin',
    name: 'Drive Admin',
    email: 'drive-admin@example.com',
    auth_type: 'oauth',
    read_only_lock: false,
    oauth_scopes: 'https://www.googleapis.com/auth/drive',
  });
  const drive = makeDrive({
    drive_id: 'drv-1',
    drive_name: 'Movies Team Drive',
    pool_id: 'pool-1',
    is_team_drive: true,
  });

  const onClose = vi.fn();
  const onRefreshAll = vi
    .spyOn(appDomainsStore, 'refreshAccountsDomain')
    .mockResolvedValue(undefined);

  const view = render(
    <ConfirmProvider>
      <PoolAuthAndCleanupModal
        pool={pool}
        accounts={[driveAdmin]}
        drives={[drive]}
        onClose={onClose}
        {...overrides}
      />
    </ConfirmProvider>
  );

  return { ...view, pool, onClose, onRefreshAll };
}

describe('PoolAuthAndCleanupModal', () => {
  it('validates direct_sa and org_group inputs before calling provision API', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({});

    // Without org-group capable account -> defaults to direct_sa; no drives -> validation error
    const { unmount } = renderModal({ drives: [] });
    expect(screen.getByRole('dialog')).toHaveAttribute('aria-modal', 'true');
    expect(
      screen.getByRole('heading', { name: '号池授权与清理 · 4K 影库并发池' })
    ).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: '批量授权（3 模式）' })).toHaveAttribute(
      'aria-selected',
      'true'
    );

    await user.click(screen.getByRole('button', { name: '执行授权' }));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请至少勾选 1 个目标共享盘' })
    );
    expect(calls).toHaveLength(0);
    unmount();

    // No drive admin -> validation error
    const { unmount: unmount2 } = renderModal({ accounts: [] });
    await user.click(screen.getByRole('button', { name: '执行授权' }));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '直加 SA 模式请选择共享盘管理员 OAuth 账号' })
    );
    unmount2();

    // With org-group capable account -> defaults to org_group; empty email -> validation error
    const orgAdmin = makeAccount({
      id: 'acc-org',
      name: 'Org Admin',
      email: 'org@company.com',
      auth_type: 'oauth',
      oauth_scopes: 'https://www.googleapis.com/auth/admin.directory.group',
    });
    renderModal({ accounts: [orgAdmin] });
    await user.click(screen.getByRole('button', { name: '执行授权' }));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'error',
        text: '域名组织群组模式请选择域名群组管理员并填写群组邮箱',
      })
    );
    expect(calls).toHaveLength(0);
  });

  it('executes direct_sa and free_group grant flows and handles warnings and API errors', async () => {
    const user = userEvent.setup();
    let modeResponse: 'ok' | 'warn' | 'error' = 'ok';
    const calls = installFetchRouter({
      'POST /api/sa-provision/run': (req) => {
        if (modeResponse === 'error') {
          return jsonResponse({ error: 'quota exceeded' }, 429);
        }
        return makeProvisionReport({
          auth_mode: req.body.auth_mode,
          group_email: req.body.group_email,
          errors: modeResponse === 'warn' ? ['1 drive skipped'] : [],
        });
      },
    });
    const { onRefreshAll } = renderModal();

    // Run direct_sa grant -> success
    await user.click(screen.getByRole('button', { name: '执行授权' }));

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0]).toMatchObject({
      method: 'POST',
      url: '/api/sa-provision/run',
      body: {
        generate_sas: false,
        pool_id: 'pool-1',
        auth_mode: 'direct_sa',
        drive_admin_account_id: 'acc-drive-admin',
        drive_ids: ['drv-1'],
        drive_role: 'reader',
        grant_group_to_drives: true,
      },
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '号池授权操作完成，并已自动刷新权限缓存' })
    );
    expect(onRefreshAll).toHaveBeenCalledTimes(1);
    expect(
      screen.getByText(/执行结果：群组 \+0 · 网盘权限 \+2 \/ 更新 1 \/ 跳过 0 · 错误 0/)
    ).toBeInTheDocument();
    expect(screen.getByText('已为共享盘添加 2 条权限')).toBeInTheDocument();

    // Switch to free_group mode -> warning report + CopySaEmailsBox rendered
    modeResponse = 'warn';
    await user.click(screen.getByRole('button', { name: /模式 2 · 免费群组/ }));
    await user.click(screen.getByRole('button', { name: '执行授权' }));

    await waitFor(() => {
      expect(calls).toHaveLength(2);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '操作结束，含 1 条告警或错误' })
    );
    expect(screen.getByRole('button', { name: /复制全部 \(2\)/ })).toBeInTheDocument();

    // API error
    modeResponse = 'error';
    await user.click(screen.getByRole('button', { name: '执行授权' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: expect.stringContaining('quota exceeded') })
      );
    });
  });

  it('switches to cleanup tab, runs Dry-Run preview and execute, and closes when pool is deleted', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/sa-provision/cleanup': (req) => {
        if (req.body.dry_run) {
          return makeCleanupReport({ dry_run: true, total_matched: 3, pool_will_delete: true });
        }
        return makeCleanupReport({
          dry_run: false,
          total_matched: 3,
          total_executed: 3,
          pool_deleted: true,
        });
      },
    });
    const { onRefreshAll, onClose } = renderModal({ initialTab: 'grant' });

    await user.click(screen.getByRole('tab', { name: /安全清理/ }));
    expect(screen.getByRole('tab', { name: /安全清理/ })).toHaveAttribute('aria-selected', 'true');

    const executeBtn = screen.getByRole('button', { name: /确认执行清理/ });
    expect(executeBtn).toBeDisabled();

    // Step 1: Dry-Run preview
    await user.click(screen.getByRole('button', { name: /演练预览 \(Dry-Run\)/ }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'info',
          text: 'Dry-Run 预览完成：共匹配 3 项待清理（尚未改动任何数据）',
        })
      );
    });
    expect(screen.getByRole('button', { name: /确认执行清理 \(3\)/ })).toBeEnabled();

    // Step 2: Confirm execute -> pool_deleted: true triggers onClose
    await user.click(screen.getByRole('button', { name: /确认执行清理 \(3\)/ }));
    expect(screen.getByText(/确认执行号池清理操作/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '确认清理' }));

    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
    });
    expect(calls.filter((c) => c.url === '/api/sa-provision/cleanup')).toHaveLength(2);
    expect(onRefreshAll).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '清理完成：共执行 3 / 3 项' })
    );
  });

  it('blocks closing while grant request is in flight and closes normally when idle', async () => {
    const user = userEvent.setup();
    let resolveGrant!: (val: SaProvisionRunReport) => void;
    installFetchRouter({
      'POST /api/sa-provision/run': () =>
        new Promise<SaProvisionRunReport>((resolve) => {
          resolveGrant = resolve;
        }),
    });
    const { onClose } = renderModal();

    await user.click(screen.getByRole('button', { name: '执行授权' }));

    await waitFor(() => {
      expect(screen.getByRole('button', { name: '关闭' })).toBeDisabled();
    });
    expect(screen.getByRole('button', { name: '执行授权' })).toBeDisabled();

    await user.click(screen.getByRole('button', { name: '关闭弹窗' }));
    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();

    resolveGrant(makeProvisionReport());
    await waitFor(() => {
      expect(screen.getByRole('button', { name: '关闭' })).toBeEnabled();
    });

    await user.click(screen.getByRole('button', { name: '关闭' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('updates org_group fields, drive admin, drive role, and target drives and renders failed steps', async () => {
    const user = userEvent.setup();
    const orgAdmin = makeAccount({
      id: 'acc-org',
      name: 'Org Admin',
      email: 'org@company.com',
      auth_type: 'oauth',
      oauth_scopes: 'https://www.googleapis.com/auth/admin.directory.group',
    });
    const driveAdmin = makeAccount({
      id: 'acc-drive-admin',
      name: 'Drive Admin',
      email: 'drive-admin@example.com',
      auth_type: 'oauth',
      read_only_lock: false,
      oauth_scopes: 'https://www.googleapis.com/auth/drive',
    });
    const calls = installFetchRouter({
      'POST /api/sa-provision/run': (req) =>
        makeProvisionReport({
          auth_mode: req.body.auth_mode,
          group_email: req.body.group_email,
          steps: [
            { stage: 'group', ok: true, message: '群组成员已同步' },
            { stage: 'drive', ok: false, message: '共享盘权限写入失败' },
          ],
          errors: ['drive write error'],
        }),
    });

    renderModal({
      accounts: [orgAdmin, driveAdmin],
      drives: [
        makeDrive({
          drive_id: 'drv-1',
          drive_name: 'Movies Team Drive',
          pool_id: 'pool-1',
          is_team_drive: true,
        }),
        makeDrive({
          drive_id: 'drv-2',
          drive_name: 'Series Team Drive',
          pool_id: 'pool-1',
          is_team_drive: true,
        }),
      ],
    });

    await user.selectOptions(screen.getByRole('combobox', { name: /域名群组管理员/ }), 'acc-org');
    await user.type(screen.getByPlaceholderText(/sa-pool@your-domain\.com/), 'pool-sa@company.com');
    await user.selectOptions(
      screen.getByRole('combobox', { name: /共享盘管理员/ }),
      'acc-drive-admin'
    );
    await user.selectOptions(screen.getByRole('combobox', { name: /授予角色/ }), 'fileOrganizer');
    await user.click(screen.getByLabelText('Series Team Drive'));

    await user.click(screen.getByRole('button', { name: '执行授权' }));

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0].body).toMatchObject({
      auth_mode: 'org_group',
      org_group_account_id: 'acc-org',
      group_email: 'pool-sa@company.com',
      drive_admin_account_id: 'acc-drive-admin',
      drive_role: 'fileOrganizer',
      drive_ids: ['drv-1'],
    });
    expect(screen.getByText('共享盘权限写入失败')).toBeInTheDocument();
  });
});
