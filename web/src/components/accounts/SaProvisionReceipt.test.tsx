import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { SaProvisionRunReport } from '../../types/accounts';
import { SaProvisionReceipt } from './SaProvisionReceipt';
import { formatSaProvisionReceiptSummary } from './sa-provision/saProvisionHelpers';
import { getToasts } from '../../stores/toastStore';

function makeReport(overrides: Partial<SaProvisionRunReport> = {}): SaProvisionRunReport {
  return {
    project_id: 'proj-1',
    pool_id: 'pool-1',
    auth_mode: 'org_group',
    created_sa_count: 0,
    created_sa_emails: [],
    target_sa_emails: [],
    group_email: '',
    group_members_added: 0,
    group_members_skipped: 0,
    drive_perms_created: 0,
    drive_perms_updated: 0,
    drive_perms_skipped: 0,
    cancelled: false,
    duration_ms: 2340,
    steps: [],
    errors: [],
    ...overrides,
  };
}

describe('SaProvisionReceipt', () => {
  it('renders full receipt details including counts, cancellation, steps, errors, and copy box', async () => {
    const user = userEvent.setup();
    const report = makeReport({
      created_sa_count: 5,
      target_sa_emails: ['sa-1@proj.iam.gserviceaccount.com', 'sa-2@proj.iam.gserviceaccount.com'],
      group_email: 'team-sa@example.com',
      group_members_added: 2,
      group_members_skipped: 1,
      drive_perms_created: 1,
      drive_perms_updated: 2,
      drive_perms_skipped: 3,
      cancelled: true,
      duration_ms: 12550,
      steps: [
        { stage: 'create_sa', ok: true, message: '已创建 5 个 SA' },
        { stage: 'drive_perm', ok: false, message: '部分共享盘授权失败' },
      ],
      errors: ['sa-2 写入群组超时'],
    });

    render(<SaProvisionReceipt report={report} />);

    expect(screen.getByText('执行回执')).toBeInTheDocument();
    expect(screen.getByText('耗时 12.6s')).toBeInTheDocument();
    expect(screen.getByText('已手动停止')).toBeInTheDocument();
    expect(screen.getByText('新签发 SA：5')).toBeInTheDocument();
    expect(screen.getByText('目标 SA 总数：2')).toBeInTheDocument();
    expect(screen.getByText('群组拉人：+2（跳过 1）')).toBeInTheDocument();
    expect(screen.getByText('网盘权限：+1 / 更新 2 / 跳过 3')).toBeInTheDocument();
    expect(screen.getByText('告警/错误：1')).toBeInTheDocument();

    expect(screen.getByText('执行步骤明细')).toBeInTheDocument();
    expect(screen.getByText('已创建 5 个 SA')).toBeInTheDocument();
    expect(screen.getByText('部分共享盘授权失败')).toBeInTheDocument();

    expect(screen.getByText('错误与跳过的条目')).toBeInTheDocument();
    expect(screen.getByText('sa-2 写入群组超时')).toBeInTheDocument();

    const writeTextSpy = vi.spyOn(navigator.clipboard, 'writeText');
    await user.click(screen.getByRole('button', { name: /复制群组邮箱/ }));
    expect(writeTextSpy).toHaveBeenCalledWith('team-sa@example.com');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已复制 群组邮箱' })
    );
  });

  it('omits optional badges and sections when report has zero counts and empty lists', () => {
    render(<SaProvisionReceipt report={makeReport({ duration_ms: 500 })} />);

    expect(screen.getByText('耗时 0.5s')).toBeInTheDocument();
    expect(screen.getByText('目标 SA 总数：0')).toBeInTheDocument();
    expect(screen.queryByText('已手动停止')).not.toBeInTheDocument();
    expect(screen.queryByText(/新签发 SA/)).not.toBeInTheDocument();
    expect(screen.queryByText(/群组拉人/)).not.toBeInTheDocument();
    expect(screen.queryByText(/网盘权限/)).not.toBeInTheDocument();
    expect(screen.queryByText(/告警\/错误/)).not.toBeInTheDocument();
    expect(screen.queryByText('执行步骤明细')).not.toBeInTheDocument();
    expect(screen.queryByText('错误与跳过的条目')).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /打开 Google Groups/ })).not.toBeInTheDocument();
  });

  it('formats concise polite receipt summaries without duplicating alert errors and passes axe-core', async () => {
    expect(formatSaProvisionReceiptSummary(null)).toBe('');

    const report = makeReport({
      created_sa_count: 3,
      target_sa_emails: ['sa-1@proj.iam.gserviceaccount.com'],
      group_members_added: 1,
      group_members_skipped: 0,
      drive_perms_created: 2,
      drive_perms_updated: 1,
      drive_perms_skipped: 0,
      cancelled: true,
      duration_ms: 4200,
      errors: ['sa-1 写入失败'],
    });
    const summary = formatSaProvisionReceiptSummary(report);
    expect(summary).toContain('执行回执：已手动停止');
    expect(summary).toContain('耗时 4.2s');
    expect(summary).toContain('新签发 SA 3 个');
    expect(summary).toContain('目标 SA 共 1 个');
    expect(summary).toContain('群组拉人新增 1、跳过 0');
    expect(summary).toContain('网盘权限新增 2、更新 1、跳过 0');
    expect(summary).not.toContain('sa-1 写入失败');

    const { container } = render(<SaProvisionReceipt report={report} />);
    expect(screen.getByRole('alert')).toHaveTextContent('sa-1 写入失败');
    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
