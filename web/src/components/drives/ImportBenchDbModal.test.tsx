import { useState } from 'react';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { installFetchRouter, jsonResponse, makeAccount } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { ImportBenchDbModal } from './ImportBenchDbModal';
import type { DriveTreeController } from './useDriveTree';

function Harness({
  initialOpen = true,
  onRefreshAll = vi.fn().mockResolvedValue(undefined),
  notify = vi.fn(),
}: {
  initialOpen?: boolean;
  onRefreshAll?: DriveTreeController['onRefreshAll'];
  notify?: DriveTreeController['notify'];
}) {
  const [showImportModal, setShowImportModal] = useState(initialOpen);
  const [importForm, setImportForm] = useState({
    sqlite_path: '/tmp/bench.db',
    account_id: 'acc-1',
  });

  const ctrl = {
    accounts: [
      makeAccount({ id: 'acc-1', name: 'Primary OAuth' }),
      makeAccount({ id: 'acc-2', name: 'Backup OAuth' }),
    ],
    onRefreshAll,
    notify,
    showImportModal,
    setShowImportModal,
    importForm,
    setImportForm,
  } as unknown as DriveTreeController;

  return <ImportBenchDbModal ctrl={ctrl} />;
}

describe('ImportBenchDbModal', () => {
  it('renders nothing when showImportModal is false', () => {
    const { container } = render(<Harness initialOpen={false} />);
    expect(container).toBeEmptyDOMElement();
  });

  it('edits form fields, imports SQLite snapshot, notifies success, and refreshes', async () => {
    const user = userEvent.setup();
    const onRefreshAll = vi.fn().mockResolvedValue(undefined);
    const notify = vi.fn();

    const calls = installFetchRouter({
      'POST /api/drives/import-bench-db': () => ({
        drives_imported: 2,
        nodes_imported: 1500,
      }),
    });

    render(<Harness onRefreshAll={onRefreshAll} notify={notify} />);

    const dialog = screen.getByRole('dialog', { name: '导入外部 SQLite 目录树快照' });
    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    const pathInput = screen.getByLabelText(/SQLite 路径/);
    await user.clear(pathInput);
    await user.type(pathInput, '/data/snapshot.sqlite');

    const accountSelect = screen.getByLabelText(/绑定账号/);
    await user.selectOptions(accountSelect, 'acc-2');

    await user.click(screen.getByRole('button', { name: '开始导入' }));

    await waitFor(() => {
      expect(onRefreshAll).toHaveBeenCalledTimes(1);
    });
    expect(calls).toHaveLength(1);
    expect(calls[0]).toMatchObject({
      method: 'POST',
      url: '/api/drives/import-bench-db',
      body: {
        sqlite_path: '/data/snapshot.sqlite',
        account_id: 'acc-2',
      },
    });
    expect(notify).toHaveBeenCalledWith('success', '导入 2 个盘，1500 节点');
    expect(
      screen.queryByRole('dialog', { name: '导入外部 SQLite 目录树快照' })
    ).not.toBeInTheDocument();
  });

  it('shows inline validation on empty submit, displays API error in modal banner, and closes on close button', async () => {
    const user = userEvent.setup();
    const onRefreshAll = vi.fn().mockResolvedValue(undefined);
    const notify = vi.fn();

    installFetchRouter({
      'POST /api/drives/import-bench-db': () => jsonResponse({ error: 'SQLite 文件不存在' }, 400),
    });

    render(<Harness onRefreshAll={onRefreshAll} notify={notify} />);

    // Empty submit surfaces inline validation without calling API
    const pathInput = screen.getByRole('textbox', { name: /SQLite 路径/ });
    await user.clear(pathInput);
    await user.click(screen.getByRole('button', { name: '开始导入' }));
    expect(screen.getByRole('alert')).toHaveTextContent('请填写 SQLite 文件路径');

    await user.type(pathInput, '/data/missing.sqlite');
    await user.click(screen.getByRole('button', { name: '开始导入' }));

    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('SQLite 文件不存在');
    });
    expect(onRefreshAll).not.toHaveBeenCalled();
    expect(screen.getByRole('dialog', { name: '导入外部 SQLite 目录树快照' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '关闭弹窗' }));
    await waitFor(() => {
      expect(
        screen.queryByRole('dialog', { name: '导入外部 SQLite 目录树快照' })
      ).not.toBeInTheDocument();
    });
  });

  it('confirms dirty close and blocks duplicate submissions or dismissal while importing', async () => {
    const user = userEvent.setup();
    let resolveImport!: (value: Response) => void;
    const calls = installFetchRouter({
      'POST /api/drives/import-bench-db': () =>
        new Promise<Response>((resolve) => {
          resolveImport = resolve;
        }),
    });

    render(
      <ConfirmProvider>
        <Harness />
      </ConfirmProvider>
    );

    await user.keyboard('{Escape}');
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(screen.getByRole('dialog', { name: '导入外部 SQLite 目录树快照' })).toBeInTheDocument();

    const submitBtn = screen.getByRole('button', { name: '开始导入' });
    fireEvent.click(submitBtn);
    fireEvent.click(submitBtn);

    expect(calls).toHaveLength(1);
    expect(screen.getByRole('button', { name: '导入中...' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '关闭弹窗' })).toBeDisabled();

    await user.keyboard('{Escape}');
    expect(screen.getByRole('dialog', { name: '导入外部 SQLite 目录树快照' })).toBeInTheDocument();

    resolveImport(jsonResponse({ drives_imported: 1, nodes_imported: 42 }));
    await waitFor(() => {
      expect(
        screen.queryByRole('dialog', { name: '导入外部 SQLite 目录树快照' })
      ).not.toBeInTheDocument();
    });
  });

  it('validates missing account_id when no accounts exist and supports form Enter submission', async () => {
    const user = userEvent.setup();
    const ctrl = {
      accounts: [],
      onRefreshAll: vi.fn().mockResolvedValue(undefined),
      notify: vi.fn(),
      showImportModal: true,
      setShowImportModal: vi.fn(),
      importForm: { sqlite_path: '/data/bench.db', account_id: '' },
      setImportForm: vi.fn(),
    } as unknown as DriveTreeController;

    render(<ImportBenchDbModal ctrl={ctrl} />);

    const pathInput = screen.getByRole('textbox', { name: /SQLite 路径/ });
    await user.click(pathInput);
    await user.keyboard('{Enter}');

    expect(screen.getByRole('alert')).toHaveTextContent('请选择绑定账号');
  });

  it('wires Cancel footer button to dirty-close confirmation and disables it while importing', async () => {
    const user = userEvent.setup();
    render(
      <ConfirmProvider>
        <Harness />
      </ConfirmProvider>
    );

    const dialog = screen.getByRole('dialog', { name: '导入外部 SQLite 目录树快照' });
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '放弃修改' }));
    expect(
      screen.queryByRole('dialog', { name: '导入外部 SQLite 目录树快照' })
    ).not.toBeInTheDocument();
  });

  it('rejects null bytes in sqlite_path, trims submitted values, and falls back for non-finite counts', async () => {
    const user = userEvent.setup();
    const onRefreshAll = vi.fn().mockResolvedValue(undefined);
    const notify = vi.fn();

    const calls = installFetchRouter({
      'POST /api/drives/import-bench-db': () => ({
        drives_imported: null,
        nodes_imported: 'invalid',
      }),
    });

    render(<Harness onRefreshAll={onRefreshAll} notify={notify} />);

    const pathInput = screen.getByRole('textbox', { name: /SQLite 路径/ });
    fireEvent.change(pathInput, { target: { value: '/tmp/bad\0.db' } });
    await user.click(screen.getByRole('button', { name: '开始导入' }));

    expect(calls).toHaveLength(0);
    expect(screen.getByRole('alert')).toHaveTextContent('SQLite 文件路径包含非法字符');

    fireEvent.change(pathInput, { target: { value: '  /data/trimmed.db  ' } });
    await user.click(screen.getByRole('button', { name: '开始导入' }));

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0].body).toEqual({
      sqlite_path: '/data/trimmed.db',
      account_id: 'acc-1',
    });
    expect(notify).toHaveBeenCalledWith('success', '导入 0 个盘，0 节点');
  });
});
