import React from 'react';
import { render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { SaCleanupReport } from '../../../types/accounts';
import { PoolCleanupDetailedReport } from './PoolCleanupDetailedReport';

function makeReport(overrides: Partial<SaCleanupReport> = {}): SaCleanupReport {
  return {
    dry_run: true,
    cancelled: false,
    duration_ms: 2450,
    total_matched: 6,
    total_executed: 0,
    drive_matched: 2,
    drive_revoked: 0,
    drive_items: [],
    is_free_google_group: false,
    free_group_manage_url: '',
    org_group_email: 'pool@example.com',
    org_group_members_matched: 1,
    org_group_members_removed: 0,
    org_group_members: [],
    org_group_will_delete: false,
    org_group_deleted: false,
    gcp_sas_matched: 2,
    gcp_sas_deleted: 0,
    gcp_sas: [],
    local_sas_matched: 1,
    local_sas_deleted: 0,
    local_sas: [],
    pool_will_delete: false,
    pool_deleted: false,
    unbound_drives: [],
    steps: [],
    errors: [],
    ...overrides,
  };
}

describe('PoolCleanupDetailedReport', () => {
  it('renders dry-run summary badges, unbound drives notice, and all 4 detail tables', () => {
    const ref = React.createRef<HTMLDivElement>();
    const report = makeReport({
      dry_run: true,
      org_group_will_delete: true,
      pool_will_delete: true,
      unbound_drives: ['Movies TD', 'Anime TD'],
      drive_items: [
        {
          drive_id: 'drv-1',
          drive_name: 'Movies TD',
          permission_id: 'perm-1',
          perm_type: 'user',
          email: 'sa-1@proj.iam.gserviceaccount.com',
          role: 'organizer',
          revoked: false,
          error: '',
        },
      ],
      org_group_members: [
        {
          group_email: 'pool@example.com',
          member_email: 'sa-1@proj.iam.gserviceaccount.com',
          removed: false,
          error: '',
        },
      ],
      gcp_sas: [
        {
          project_id: 'proj-1',
          sa_email: 'sa-1@proj-1.iam.gserviceaccount.com',
          exists_in_gcp: true,
          deleted: false,
          error: '',
        },
        {
          project_id: 'proj-1',
          sa_email: 'sa-2@proj-1.iam.gserviceaccount.com',
          exists_in_gcp: false,
          deleted: false,
          error: '',
        },
      ],
      local_sas: [
        {
          account_id: 'sa-1',
          name: 'sf-sa-01',
          email: 'sa-1@proj-1.iam.gserviceaccount.com',
          will_delete: true,
          used_as_drive_primary: false,
          shared_with_other_pools: false,
          deleted: false,
        },
        {
          account_id: 'sa-2',
          name: 'sf-sa-02',
          email: 'sa-2@proj-1.iam.gserviceaccount.com',
          will_delete: false,
          used_as_drive_primary: true,
          shared_with_other_pools: false,
          deleted: false,
        },
        {
          account_id: 'sa-3',
          name: 'sf-sa-03',
          email: 'sa-3@proj-1.iam.gserviceaccount.com',
          will_delete: false,
          used_as_drive_primary: false,
          shared_with_other_pools: true,
          deleted: false,
        },
      ],
      steps: [{ stage: 'preview', ok: true, message: '预演扫描完成' }],
    });

    render(<PoolCleanupDetailedReport report={report} resultRef={ref} />);

    expect(ref.current).toBeInstanceOf(HTMLDivElement);
    expect(
      screen.getByText('预览结果：共匹配 6 项待清理（尚未改动任何云端或本地数据）')
    ).toBeInTheDocument();
    expect(screen.getByText('共享盘收回 2')).toBeInTheDocument();
    expect(screen.getByText('+ 删群')).toBeInTheDocument();
    expect(screen.getByText('GCP SA 2')).toBeInTheDocument();
    expect(screen.getByText('+ 删池')).toBeInTheDocument();
    expect(
      screen.getByText(
        '删池后将自动解绑网盘（仅清除号池绑定，不影响网盘本身）：Movies TD、Anime TD'
      )
    ).toBeInTheDocument();

    // Verify all 4 tables render expected status pills
    const tables = screen.getAllByRole('table');
    expect(tables).toHaveLength(4);
    expect(within(tables[0]).getByText('organizer · 待收回')).toBeInTheDocument();
    expect(within(tables[1]).getByText('待移出')).toBeInTheDocument();
    expect(within(tables[2]).getByText('云端存在 · 待删除')).toBeInTheDocument();
    expect(within(tables[2]).getByText('云端已不存在')).toBeInTheDocument();
    expect(within(tables[3]).getByText('待删除')).toBeInTheDocument();
    expect(within(tables[3]).getByText('保护跳过（网盘主号/Push号）')).toBeInTheDocument();
    expect(within(tables[3]).getByText('保护跳过（其他号池仍引用）')).toBeInTheDocument();
    expect(screen.getByText('预演扫描完成')).toBeInTheDocument();
  });

  it('renders executed success state with duration, completed pills, and post-GCP-delete hint', () => {
    const ref = React.createRef<HTMLDivElement>();
    const report = makeReport({
      dry_run: false,
      duration_ms: 3460,
      total_matched: 4,
      total_executed: 4,
      drive_matched: 1,
      drive_revoked: 1,
      org_group_members_matched: 1,
      org_group_members_removed: 1,
      org_group_will_delete: true,
      org_group_deleted: true,
      gcp_sas_matched: 2,
      gcp_sas_deleted: 2,
      local_sas_matched: 0,
      local_sas_deleted: 0,
      pool_will_delete: false,
      pool_deleted: false,
      drive_items: [
        {
          drive_id: 'drv-1',
          drive_name: 'Movies TD',
          permission_id: 'p1',
          perm_type: 'user',
          email: 'sa-1@proj.iam.gserviceaccount.com',
          role: 'fileOrganizer',
          revoked: true,
          error: '',
        },
      ],
      org_group_members: [
        {
          group_email: 'pool@example.com',
          member_email: 'sa-1@proj.iam.gserviceaccount.com',
          removed: true,
          error: '',
        },
      ],
      gcp_sas: [
        {
          project_id: 'proj-1',
          sa_email: 'sa-1@proj-1.iam.gserviceaccount.com',
          exists_in_gcp: true,
          deleted: true,
          error: '',
        },
      ],
      errors: [],
    });

    render(<PoolCleanupDetailedReport report={report} resultRef={ref} />);

    expect(screen.getByText('清理完成，共执行 4 / 4 项 · 耗时 3.5s')).toBeInTheDocument();
    expect(screen.getByText('共享盘收回 1/1')).toBeInTheDocument();
    expect(screen.getByText(/\+ 已删群/)).toBeInTheDocument();
    expect(screen.getByText('GCP SA 2/2')).toBeInTheDocument();
    expect(screen.getByText('fileOrganizer · 已收回')).toBeInTheDocument();
    expect(screen.getByText('已移出')).toBeInTheDocument();
    expect(screen.getByText('已删除')).toBeInTheDocument();

    // Post-GCP-delete hint shown when gcp_sas_deleted > 0, local_sas_deleted === 0, !pool_deleted
    expect(screen.getByText(/云端 SA 已删除，本地记录尚未清理/)).toBeInTheDocument();
  });

  it('renders executed state with pool deleted badge, item-level errors, and group delete failure', () => {
    const ref = React.createRef<HTMLDivElement>();
    const report = makeReport({
      dry_run: false,
      duration_ms: 1200,
      total_matched: 3,
      total_executed: 1,
      org_group_will_delete: true,
      org_group_deleted: false,
      pool_will_delete: true,
      pool_deleted: true,
      gcp_sas_deleted: 1,
      local_sas_deleted: 1,
      drive_items: [
        {
          drive_id: 'drv-1',
          drive_name: 'Movies TD',
          permission_id: 'p1',
          perm_type: 'user',
          email: 'sa-1@proj.iam.gserviceaccount.com',
          role: 'organizer',
          revoked: false,
          error: '403 insufficientFilePermissions',
        },
      ],
      org_group_members: [
        {
          group_email: 'pool@example.com',
          member_email: 'sa-1@proj.iam.gserviceaccount.com',
          removed: false,
          error: 'member not found',
        },
      ],
      gcp_sas: [
        {
          project_id: 'proj-1',
          sa_email: 'sa-1@proj-1.iam.gserviceaccount.com',
          exists_in_gcp: true,
          deleted: false,
          error: 'IAM rate limit',
        },
      ],
      local_sas: [
        {
          account_id: 'sa-1',
          name: 'sf-sa-01',
          email: 'sa-1@proj-1.iam.gserviceaccount.com',
          will_delete: true,
          used_as_drive_primary: false,
          shared_with_other_pools: false,
          deleted: true,
        },
      ],
      errors: ['删除域名群组失败：403'],
    });

    render(<PoolCleanupDetailedReport report={report} resultRef={ref} />);

    expect(screen.getByText('+ 删群失败')).toBeInTheDocument();
    expect(screen.getByText(/\+ 已删池/)).toBeInTheDocument();
    expect(screen.getByText('403 insufficientFilePermissions')).toBeInTheDocument();
    expect(screen.getByText('member not found')).toBeInTheDocument();
    expect(screen.getByText('IAM rate limit')).toBeInTheDocument();
    expect(screen.getByText('删除域名群组失败：403')).toBeInTheDocument();

    // Post-GCP-delete hint hidden because local_sas_deleted > 0 and pool_deleted is true
    expect(screen.queryByText(/云端 SA 已删除，本地记录尚未清理/)).not.toBeInTheDocument();
  });

  it('omits all detail tables when item lists are empty', () => {
    const ref = React.createRef<HTMLDivElement>();
    render(<PoolCleanupDetailedReport report={makeReport()} resultRef={ref} />);
    expect(screen.queryAllByRole('table')).toHaveLength(0);
  });
});
