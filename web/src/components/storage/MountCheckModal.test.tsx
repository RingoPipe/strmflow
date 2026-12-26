import { useState } from 'react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { ConfigArrayModalState } from '../../hooks/useConfigArrayModal';
import type { CloudStatusRule } from '../../types/config';
import { MountCheckModal } from './MountCheckModal';

function makeCheck(overrides: Partial<CloudStatusRule> = {}): CloudStatusRule {
  return {
    id: 'mnt-1',
    name: '',
    enabled: true,
    sign_file: '',
    sign_file_url: '',
    ...overrides,
  };
}

describe('MountCheckModal', () => {
  it('updates mount check fields in create mode and invokes save', async () => {
    const user = userEvent.setup();
    const onSave = vi.fn(async () => true);
    let latest: ConfigArrayModalState<CloudStatusRule> | null = null;

    function Harness() {
      const [editing, setEditing] = useState<ConfigArrayModalState<CloudStatusRule>>({
        idx: -1,
        item: makeCheck(),
      });
      latest = editing;
      return (
        <MountCheckModal
          editing={editing}
          onChange={setEditing}
          onClose={vi.fn()}
          onSave={onSave}
        />
      );
    }

    render(<Harness />);

    const dialog = screen.getByRole('dialog', { name: '添加掉盘检测组' });
    await user.type(within(dialog).getByLabelText(/配置组名称/), 'Main Mount');
    await user.type(within(dialog).getByLabelText('本地标志文件'), '/mnt/gd/.ok');
    await user.type(within(dialog).getByLabelText('远程探活 URL'), 'http://127.0.0.1:5244/ping');

    expect(latest!.item).toMatchObject({
      name: 'Main Mount',
      sign_file: '/mnt/gd/.ok',
      sign_file_url: 'http://127.0.0.1:5244/ping',
    });

    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    expect(onSave).toHaveBeenCalledTimes(1);

    const axeResults = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('renders edit mode title and existing values', () => {
    render(
      <MountCheckModal
        editing={{
          idx: 0,
          item: makeCheck({
            name: 'Existing Mount',
            sign_file: '/mnt/ok',
            sign_file_url: 'http://127.0.0.1:8080/health',
          }),
        }}
        onChange={vi.fn()}
        onClose={vi.fn()}
        onSave={vi.fn(async () => true)}
      />
    );

    const dialog = screen.getByRole('dialog', { name: '编辑掉盘检测组' });
    expect(within(dialog).getByLabelText(/配置组名称/)).toHaveValue('Existing Mount');
    expect(within(dialog).getByLabelText('本地标志文件')).toHaveValue('/mnt/ok');
    expect(within(dialog).getByLabelText('远程探活 URL')).toHaveValue(
      'http://127.0.0.1:8080/health'
    );
  });

  it('disables actions while saving and displays validation error', () => {
    render(
      <MountCheckModal
        editing={{ idx: -1, item: makeCheck() }}
        saving={true}
        fieldErrors={{ name: '请填写配置组名称' }}
        onChange={vi.fn()}
        onClose={vi.fn()}
        onSave={vi.fn(async () => true)}
      />
    );

    const dialog = screen.getByRole('dialog', { name: '添加掉盘检测组' });
    expect(within(dialog).getByRole('button', { name: '取消' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '保存中...' })).toBeDisabled();
    expect(within(dialog).getByText('请填写配置组名称')).toBeInTheDocument();
  });
});
