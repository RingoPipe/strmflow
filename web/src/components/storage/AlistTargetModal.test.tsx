import { useState } from 'react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { ConfigArrayModalState } from '../../hooks/useConfigArrayModal';
import type { AlistTarget } from '../../types/config';
import { AlistTargetModal } from './AlistTargetModal';

function makeAlist(overrides: Partial<AlistTarget> = {}): AlistTarget {
  return {
    id: 'al-1',
    name: 'Main Alist',
    enabled: true,
    host: 'http://127.0.0.1:5244',
    token: '',
    timeout_seconds: 60,
    mappings: [],
    regex_mappings: [],
    ...overrides,
  };
}

describe('AlistTargetModal', () => {
  it('supports create mode editing, secret token masking, path mappings, test, and save', async () => {
    const user = userEvent.setup();
    const onTest = vi.fn(async () => {});
    const onSave = vi.fn(async () => true);

    function Harness() {
      const [editing, setEditing] = useState<ConfigArrayModalState<AlistTarget>>({
        idx: -1,
        item: makeAlist({ name: '', host: '' }),
      });
      return (
        <AlistTargetModal
          editing={editing}
          onChange={setEditing}
          onClose={vi.fn()}
          onTest={onTest}
          onSave={onSave}
        />
      );
    }

    render(<Harness />);

    const dialog = screen.getByRole('dialog', { name: '添加 Alist 实例' });
    await user.type(within(dialog).getByLabelText(/名称/), 'Edge Alist');
    await user.type(within(dialog).getByLabelText(/Alist 地址/), 'http://10.0.0.5:5244');

    const tokenInput = within(dialog).getByLabelText(/管理 Token/);
    expect(tokenInput).toHaveAttribute('type', 'password');
    await user.type(tokenInput, 'alist-secret-token');

    await user.click(within(dialog).getByRole('button', { name: /添加前缀映射/ }));
    await user.type(within(dialog).getByLabelText('源路径前缀 1'), '/gd');
    await user.type(within(dialog).getByLabelText('目标路径前缀 1'), '/openlist/gd');

    await user.click(within(dialog).getByRole('button', { name: '测试连接' }));
    expect(onTest).toHaveBeenCalledWith(
      expect.objectContaining({
        name: 'Edge Alist',
        host: 'http://10.0.0.5:5244',
        token: 'alist-secret-token',
        mappings: [{ from_prefix: '/gd', to_prefix: '/openlist/gd' }],
      })
    );

    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    expect(onSave).toHaveBeenCalledTimes(1);

    const axeResults = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('renders edit mode title and leave-blank placeholder for existing token', () => {
    render(
      <AlistTargetModal
        editing={{ idx: 0, item: makeAlist() }}
        onChange={vi.fn()}
        onClose={vi.fn()}
        onTest={vi.fn(async () => {})}
        onSave={vi.fn(async () => true)}
      />
    );

    const dialog = screen.getByRole('dialog', { name: '编辑 Alist 实例' });
    expect(within(dialog).getByPlaceholderText('留空保持不变')).toBeInTheDocument();
  });

  it('disables actions while saving and renders field validation errors', () => {
    render(
      <AlistTargetModal
        editing={{ idx: -1, item: makeAlist({ name: '', host: '', token: '' }) }}
        saving={true}
        fieldErrors={{
          name: '请填写名称',
          host: '请填写 Alist 地址',
          token: '请填写管理 Token',
        }}
        onChange={vi.fn()}
        onClose={vi.fn()}
        onTest={vi.fn(async () => {})}
        onSave={vi.fn(async () => true)}
      />
    );

    const dialog = screen.getByRole('dialog', { name: '添加 Alist 实例' });
    expect(within(dialog).getByRole('button', { name: '取消' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '测试连接' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '保存中...' })).toBeDisabled();
    expect(within(dialog).getByText('请填写名称')).toBeInTheDocument();
    expect(within(dialog).getByText('请填写 Alist 地址')).toBeInTheDocument();
    expect(within(dialog).getByText('请填写管理 Token')).toBeInTheDocument();
  });
});
