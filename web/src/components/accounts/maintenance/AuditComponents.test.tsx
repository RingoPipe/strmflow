import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../../api/accounts';
import type { AccountAuditResp, CleanupInvalidAccountsResp } from '../../../types';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { AuditModalFooter } from './AuditModalFooter';
import { AuditResultsTable } from './AuditResultsTable';
import { AuditSummaryCards } from './AuditSummaryCards';
import { AuditToolbar } from './AuditToolbar';
import { InvalidAccountAuditModal } from './InvalidAccountAuditModal';
import type { AccountAuditItem } from './auditHelpers';

function makeAuditItem(overrides: Partial<AccountAuditItem> = {}): AccountAuditItem {
  return {
    account_id: 'acc-1',
    name: 'SA Worker 1',
    email: 'sa-1@proj.iam.gserviceaccount.com',
    auth_type: 'service_account',
    sa_project_id: 'proj-1',
    enabled: true,
    status: 'dead',
    latency_ms: 88,
    reason: 'invalid_grant: account deleted',
    pool_names: ['Pool A'],
    bound_drives: [],
    is_drive_primary: false,
    ...overrides,
  };
}

function makeAuditResp(overrides: Partial<AccountAuditResp> = {}): AccountAuditResp {
  return {
    pool_id: 'pool-1',
    pool_name: 'Main Pool',
    total: 5,
    ok_count: 2,
    dead_count: 1,
    no_drive_count: 1,
    transient_count: 1,
    dangling_account_ids: [],
    items: [],
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('AuditComponents', () => {
  describe('AuditSummaryCards', () => {
    it('renders all 5 counters, dangling warning, and cleanup result including skipped_bound', () => {
      const cleanRes: CleanupInvalidAccountsResp = {
        ok: true,
        mode: 'delete_accounts',
        deleted_count: 2,
        removed_from_pool: 1,
        dangling_pruned: 3,
        skipped_bound: [{ account_id: 'acc-primary', name: 'Primary OAuth', drives: ['Movies'] }],
      };

      render(
        <AuditSummaryCards
          audit={makeAuditResp({ dangling_account_ids: ['gone-1', 'gone-2'] })}
          hasDangling={true}
          cleanRes={cleanRes}
        />
      );

      expect(screen.getByText('检测总数')).toBeInTheDocument();
      expect(screen.getByText('5')).toBeInTheDocument();
      expect(screen.getByText('正常可用')).toBeInTheDocument();
      expect(screen.getByText('确定失效 (dead)')).toBeInTheDocument();
      expect(screen.getByText('无共享盘权限')).toBeInTheDocument();
      expect(screen.getByText('临时网络异常')).toBeInTheDocument();
      expect(screen.getByText(/条号池悬空账号引用/)).toBeInTheDocument();
      expect(screen.getByText(/上次清理完成/)).toBeInTheDocument();
      expect(screen.getByText(/已跳过 1 个正在充当网盘主账号的受保护记录/)).toBeInTheDocument();
    });
  });

  describe('AuditToolbar', () => {
    it('renders filter tabs, triggers bulk selection actions, and shows cleanup mode selector only when poolId is set', async () => {
      const user = userEvent.setup();
      const onFilterModeChange = vi.fn();
      const onCleanupModeChange = vi.fn();
      const onSelectAllDead = vi.fn();
      const onClearSelection = vi.fn();

      const { rerender } = render(
        <AuditToolbar
          audit={makeAuditResp()}
          poolId=""
          filterMode="abnormal"
          cleanupMode="delete_accounts"
          onFilterModeChange={onFilterModeChange}
          onCleanupModeChange={onCleanupModeChange}
          onSelectAllDead={onSelectAllDead}
          onClearSelection={onClearSelection}
        />
      );

      expect(screen.queryByRole('combobox')).not.toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: /确定失效 1/ }));
      expect(onFilterModeChange).toHaveBeenCalledWith('dead');

      await user.click(screen.getByRole('button', { name: '全选确定失效' }));
      expect(onSelectAllDead).toHaveBeenCalledTimes(1);

      await user.click(screen.getByRole('button', { name: '清空勾选' }));
      expect(onClearSelection).toHaveBeenCalledTimes(1);

      rerender(
        <AuditToolbar
          audit={makeAuditResp()}
          poolId="pool-1"
          filterMode="abnormal"
          cleanupMode="remove_from_pool"
          onFilterModeChange={onFilterModeChange}
          onCleanupModeChange={onCleanupModeChange}
          onSelectAllDead={onSelectAllDead}
          onClearSelection={onClearSelection}
        />
      );

      const select = screen.getByRole('combobox');
      await user.selectOptions(select, 'delete_accounts');
      expect(onCleanupModeChange).toHaveBeenCalledWith('delete_accounts');
    });
  });

  describe('AuditResultsTable', () => {
    it('renders empty state messages for abnormal vs other filter modes', () => {
      const { rerender } = render(
        <AuditResultsTable
          items={[]}
          filterMode="abnormal"
          cleanupMode="delete_accounts"
          selectedSet={new Set()}
          onToggleAccount={vi.fn()}
        />
      );

      expect(screen.getByText('全部账号凭证均正常，未检测到失效账号')).toBeInTheDocument();

      rerender(
        <AuditResultsTable
          items={[]}
          filterMode="dead"
          cleanupMode="delete_accounts"
          selectedSet={new Set()}
          onToggleAccount={vi.fn()}
        />
      );

      expect(screen.getByText('当前筛选下没有记录')).toBeInTheDocument();
    });

    it('locks primary drive accounts only in delete_accounts mode and allows toggling in remove_from_pool mode', async () => {
      const user = userEvent.setup();
      const onToggleAccount = vi.fn();
      const items: AccountAuditItem[] = [
        makeAuditItem({
          account_id: 'sa-1',
          name: 'SA Worker 1',
          auth_type: 'service_account',
          pool_names: ['Pool A'],
        }),
        makeAuditItem({
          account_id: 'oauth-primary',
          name: 'Primary OAuth',
          email: '',
          auth_type: 'oauth',
          is_drive_primary: true,
          pool_names: [],
          bound_drives: ['Movies'],
        }),
      ];

      const { rerender } = render(
        <AuditResultsTable
          items={items}
          filterMode="all"
          cleanupMode="delete_accounts"
          selectedSet={new Set(['sa-1', 'oauth-primary'])}
          onToggleAccount={onToggleAccount}
        />
      );

      expect(screen.getByText('SA')).toBeInTheDocument();
      expect(screen.getByText('OAuth')).toBeInTheDocument();
      expect(screen.getByText('池：Pool A')).toBeInTheDocument();
      expect(screen.getByText('未入池')).toBeInTheDocument();
      expect(screen.getByText('绑定：Movies')).toBeInTheDocument();

      const selectHeader = screen.getByRole('columnheader', { name: '选' });
      expect(selectHeader).toHaveClass('w-11', 'lg:w-9');

      const checkboxes = screen.getAllByRole('checkbox');
      expect(checkboxes[0]).toBeEnabled();
      expect(checkboxes[0]).toBeChecked();
      expect(checkboxes[0]).toHaveAccessibleName('选择账号 SA Worker 1');
      expect(checkboxes[0]).toHaveAttribute('title', '勾选清理');
      expect(checkboxes[0]).toHaveClass('accent-red-600', 'dark:accent-red-400', 'text-ink-danger');
      expect(checkboxes[0].closest('label')).toHaveClass(
        'min-h-[44px]',
        'min-w-[44px]',
        'lg:min-h-6',
        'lg:min-w-6'
      );

      expect(checkboxes[1]).toBeDisabled();
      expect(checkboxes[1]).not.toBeChecked();
      expect(checkboxes[1]).toHaveAccessibleName('选择账号 Primary OAuth');
      expect(checkboxes[1]).toHaveAttribute(
        'title',
        '该账号正在充当网盘主账号，受保护禁止批量删除'
      );
      expect(checkboxes[1].closest('label')).toHaveClass(
        'min-h-[44px]',
        'min-w-[44px]',
        'lg:min-h-6',
        'lg:min-w-6',
        'cursor-not-allowed'
      );

      await user.click(checkboxes[0]);
      expect(onToggleAccount).toHaveBeenCalledWith('sa-1', false);

      // In remove_from_pool mode, primary account is NOT locked
      rerender(
        <AuditResultsTable
          items={items}
          filterMode="all"
          cleanupMode="remove_from_pool"
          selectedSet={new Set(['oauth-primary'])}
          onToggleAccount={onToggleAccount}
        />
      );

      const poolCheckboxes = screen.getAllByRole('checkbox');
      expect(poolCheckboxes[1]).toBeEnabled();
      expect(poolCheckboxes[1]).toBeChecked();
    });
  });

  describe('AuditModalFooter', () => {
    it('renders counts, disables controls during loading/cleaning, and wires action callbacks', async () => {
      const user = userEvent.setup();
      const onRerunAudit = vi.fn();
      const onClose = vi.fn();
      const onExecuteCleanup = vi.fn();

      const { rerender } = render(
        <AuditModalFooter
          audit={makeAuditResp({ dangling_account_ids: ['gone-1'] })}
          selectedCount={2}
          hasDangling={true}
          loading={false}
          cleaning={false}
          canExecute={true}
          cleanupMode="remove_from_pool"
          onRerunAudit={onRerunAudit}
          onClose={onClose}
          onExecuteCleanup={onExecuteCleanup}
        />
      );

      expect(screen.getByText(/\+ 1 条悬空池引用将自动修剪/)).toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: '重新检测' }));
      expect(onRerunAudit).toHaveBeenCalledTimes(1);

      await user.click(screen.getByRole('button', { name: '关闭' }));
      expect(onClose).toHaveBeenCalledTimes(1);

      await user.click(screen.getByRole('button', { name: '移出号池 (2)' }));
      expect(onExecuteCleanup).toHaveBeenCalledTimes(1);

      rerender(
        <AuditModalFooter
          audit={makeAuditResp()}
          selectedCount={2}
          hasDangling={false}
          loading={false}
          cleaning={true}
          canExecute={false}
          cleanupMode="delete_accounts"
          onRerunAudit={onRerunAudit}
          onClose={onClose}
          onExecuteCleanup={onExecuteCleanup}
        />
      );

      expect(screen.getByRole('button', { name: '重新检测' })).toBeDisabled();
      expect(screen.getByRole('button', { name: '关闭' })).toBeDisabled();
      expect(screen.getByRole('button', { name: '清理中...' })).toBeDisabled();
    });
  });

  describe('InvalidAccountAuditModal dialog & keyboard accessibility', () => {
    it('renders accessible dialog, closes on Escape, cancels cleanup when confirm is dismissed, and passes axe-core', async () => {
      const user = userEvent.setup();
      const onClose = vi.fn();
      vi.spyOn(accountsApi, 'auditAccounts').mockResolvedValueOnce(
        makeAuditResp({
          pool_id: '',
          pool_name: '',
          total: 1,
          dead_count: 1,
          items: [makeAuditItem({ account_id: 'sa-1', name: 'Dead SA', status: 'dead' })],
        })
      );
      const cleanupSpy = vi.spyOn(accountsApi, 'cleanupInvalidAccounts');

      render(
        <ConfirmProvider>
          <InvalidAccountAuditModal
            onClose={onClose}
            onCleaned={vi.fn().mockResolvedValue(undefined)}
            notify={vi.fn()}
          />
        </ConfirmProvider>
      );

      const dialog = await screen.findByRole('dialog');
      expect(dialog).toBeInTheDocument();
      expect(await screen.findByText('Dead SA')).toBeInTheDocument();

      // Open confirm dialog and cancel
      await user.click(screen.getByRole('button', { name: /清理所选账号 \(1\)/ }));
      const cancelBtn = await screen.findByRole('button', { name: '取消' });
      await user.click(cancelBtn);
      expect(cleanupSpy).not.toHaveBeenCalled();

      // Accessibility audit on the modal dialog
      const results = await axe.run(dialog, {
        rules: {
          'color-contrast': { enabled: false },
          'label-title-only': { enabled: false },
        },
      });
      expect(results.violations).toEqual([]);

      // Pressing Escape invokes onClose
      await user.keyboard('{Escape}');
      await waitFor(() => {
        expect(onClose).toHaveBeenCalledTimes(1);
      });
    });
  });
});
