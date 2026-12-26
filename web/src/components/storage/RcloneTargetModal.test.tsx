import { useState } from 'react';
import { fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { ConfigArrayModalState } from '../../hooks/useConfigArrayModal';
import type { RcloneTarget } from '../../types/config';
import { RcloneTargetModal } from './RcloneTargetModal';

function makeRclone(overrides: Partial<RcloneTarget> = {}): RcloneTarget {
  return {
    id: 'rc-1',
    name: 'Edge Rclone',
    enabled: true,
    host: 'http://127.0.0.1:5572',
    endpoint: '/vfs/refresh',
    username: 'ops',
    password: '',
    timeout_seconds: 60,
    wait_sync: true,
    mappings: [],
    regex_mappings: [],
    ...overrides,
  };
}

describe('RcloneTargetModal', () => {
  it('renders create mode fields, updates values, and invokes test and save callbacks', async () => {
    const user = userEvent.setup();
    const onTest = vi.fn(async () => {});
    const onSave = vi.fn(async () => true);
    const onClose = vi.fn();

    function Harness() {
      const [editing, setEditing] = useState<ConfigArrayModalState<RcloneTarget>>({
        idx: -1,
        item: makeRclone({ name: '', host: '' }),
      });
      return (
        <RcloneTargetModal
          editing={editing}
          sharedRegexMappings={[]}
          onChange={setEditing}
          onClose={onClose}
          onTest={onTest}
          onSave={onSave}
        />
      );
    }

    render(<Harness />);

    const dialog = screen.getByRole('dialog', { name: '添加 Rclone 实例' });
    expect(within(dialog).queryByRole('button', { name: '清除密码' })).not.toBeInTheDocument();

    await user.type(within(dialog).getByLabelText(/实例名称/), 'Media RC');
    await user.type(within(dialog).getByLabelText(/RC 地址/), 'http://10.0.0.2:5572');
    await user.selectOptions(within(dialog).getByLabelText('刷新端点'), '/rc/vfs/refresh');

    const timeoutInput = within(dialog).getByLabelText('超时时间 (秒)');
    fireEvent.change(timeoutInput, { target: { value: '120' } });

    await user.click(within(dialog).getByRole('switch'));
    await user.click(within(dialog).getByRole('button', { name: /添加前缀映射/ }));
    await user.type(within(dialog).getByLabelText('源路径前缀 1'), '/gd');
    await user.type(within(dialog).getByLabelText('目标路径前缀 1'), '/mnt/gd');

    await user.click(within(dialog).getByRole('button', { name: '测试连接' }));
    expect(onTest).toHaveBeenCalledWith(
      expect.objectContaining({
        name: 'Media RC',
        host: 'http://10.0.0.2:5572',
        endpoint: '/rc/vfs/refresh',
        timeout_seconds: 120,
        wait_sync: false,
        mappings: [{ from_prefix: '/gd', to_prefix: '/mnt/gd' }],
      })
    );

    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    expect(onSave).toHaveBeenCalledTimes(1);

    const axeResults = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('supports edit mode clear_password toggle and resets clear_password when typing a new password', async () => {
    const user = userEvent.setup();
    let latest: ConfigArrayModalState<RcloneTarget> | null = null;

    function Harness() {
      const [editing, setEditing] = useState<ConfigArrayModalState<RcloneTarget>>({
        idx: 0,
        item: makeRclone(),
      });
      latest = editing;
      return (
        <RcloneTargetModal
          editing={editing}
          sharedRegexMappings={[]}
          onChange={setEditing}
          onClose={vi.fn()}
          onTest={vi.fn(async () => {})}
          onSave={vi.fn(async () => true)}
        />
      );
    }

    render(<Harness />);

    const dialog = screen.getByRole('dialog', { name: '编辑 Rclone 实例' });
    const passwordInput = within(dialog).getByPlaceholderText('留空保持不变');
    expect(passwordInput).toHaveAttribute('type', 'password');

    await user.click(within(dialog).getByRole('button', { name: '清除密码' }));
    expect(within(dialog).getByRole('button', { name: '取消清除' })).toBeInTheDocument();
    expect(latest!.item.clear_password).toBe(true);

    // Typing a new password clears clear_password flag
    await user.type(passwordInput, 'new-pass');
    expect(latest!.item.password).toBe('new-pass');
    expect(latest!.item.clear_password).toBe(false);
    expect(within(dialog).getByRole('button', { name: '清除密码' })).toBeInTheDocument();
  });

  it('handles default endpoint fallback, username and regex edits, and saving busy state', async () => {
    const user = userEvent.setup();
    let latest: ConfigArrayModalState<RcloneTarget> | null = null;

    function Harness({ saving = false }: { saving?: boolean }) {
      const [editing, setEditing] = useState<ConfigArrayModalState<RcloneTarget>>({
        idx: -1,
        item: makeRclone({
          endpoint: '',
          username: '',
          regex_mappings: undefined as unknown as RcloneTarget['regex_mappings'],
        }),
      });
      latest = editing;
      return (
        <RcloneTargetModal
          editing={editing}
          saving={saving}
          fieldErrors={{ name: '请填写实例名称', host: '请填写 RC 地址' }}
          sharedRegexMappings={[]}
          onChange={setEditing}
          onClose={vi.fn()}
          onTest={vi.fn(async () => {})}
          onSave={vi.fn(async () => true)}
        />
      );
    }

    const { rerender } = render(<Harness />);
    const dialog = screen.getByRole('dialog', { name: '添加 Rclone 实例' });
    expect(within(dialog).getByLabelText('刷新端点')).toHaveValue('/vfs/refresh');
    expect(within(dialog).getByText('请填写实例名称')).toBeInTheDocument();
    expect(within(dialog).getByText('请填写 RC 地址')).toBeInTheDocument();

    await user.type(within(dialog).getByLabelText('用户名'), 'rclone-user');
    await user.click(within(dialog).getByRole('button', { name: /添加正则规则/ }));
    await user.type(within(dialog).getByLabelText('正则表达式 1'), '^/src/(.*)$');
    await user.type(within(dialog).getByLabelText('替换值 1'), '/dst/$1');

    expect(latest!.item.username).toBe('rclone-user');
    expect(latest!.item.regex_mappings).toEqual([{ regex: '^/src/(.*)$', replacement: '/dst/$1' }]);

    rerender(<Harness saving={true} />);
    expect(within(dialog).getByRole('button', { name: '取消' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '测试连接' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '保存中...' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '保存中...' })).toHaveAttribute(
      'aria-busy',
      'true'
    );
  });
});
