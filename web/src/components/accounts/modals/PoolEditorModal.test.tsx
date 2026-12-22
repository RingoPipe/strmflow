import { useState } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount } from '../../../test/fixtures';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { PoolCopySaEmailsModal, PoolEditorModal, type EditingPoolDraft } from './PoolEditorModal';
import { getToasts } from '../../../stores/toastStore';

function makeDraft(overrides: Partial<EditingPoolDraft> = {}): EditingPoolDraft {
  return {
    name: '',
    description: '',
    account_ids: [],
    strategy: 'least_inflight',
    cooldown_base_secs: 60,
    ...overrides,
  };
}

describe('PoolEditorModal', () => {
  it('renders create mode, validates blank name, and updates fields and members', async () => {
    const user = userEvent.setup();
    const onSave = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();
    const oauthAcc = makeAccount({
      id: 'acc-oauth',
      name: 'Admin OAuth',
      email: 'admin@example.com',
      auth_type: 'oauth',
      read_only_lock: false,
    });
    const saAcc = makeAccount({
      id: 'acc-sa-1',
      name: 'SA Worker 01',
      email: 'sa-01@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
      read_only_lock: true,
    });

    function StatefulEditor() {
      const [draft, setDraft] = useState<EditingPoolDraft>(makeDraft());
      return (
        <PoolEditorModal
          editingPool={draft}
          accounts={[oauthAcc, saAcc]}
          saving={false}
          onChange={setDraft}
          onToggleMember={(aid) =>
            setDraft((prev) => ({
              ...prev,
              account_ids: prev.account_ids.includes(aid)
                ? prev.account_ids.filter((id) => id !== aid)
                : [...prev.account_ids, aid],
            }))
          }
          onSave={onSave}
          onClose={onClose}
        />
      );
    }

    render(<StatefulEditor />);

    expect(screen.getByRole('dialog')).toHaveAttribute('aria-modal', 'true');
    expect(screen.getByRole('heading', { name: '新建 Google 号池' })).toBeInTheDocument();

    const saveBtn = screen.getByRole('button', { name: '保存号池' });
    expect(saveBtn).toBeDisabled();

    // Fill required name & optional fields
    const nameInput = screen.getByLabelText(/号池名称/);
    await user.type(nameInput, '   ');
    expect(saveBtn).toBeDisabled();

    await user.clear(nameInput);
    await user.type(nameInput, '动漫只读并发池');
    expect(saveBtn).toBeEnabled();

    await user.type(screen.getByLabelText(/备注说明/), '4K 影库专用');

    const strategySelect = screen.getByLabelText(/API 调度策略/, {
      selector: 'select',
    }) as HTMLSelectElement;
    await user.selectOptions(strategySelect, 'failover');
    expect(strategySelect.value).toBe('failover');

    const cooldownInput = screen.getByLabelText(/429 冷却基准/, {
      selector: 'input',
    }) as HTMLInputElement;
    fireEvent.change(cooldownInput, { target: { value: '0' } });
    expect(cooldownInput.value).toBe('15');
    fireEvent.change(cooldownInput, { target: { value: '120' } });
    expect(cooldownInput.value).toBe('120');

    // Member badges & toggling
    expect(screen.getByText('OAuth')).toBeInTheDocument();
    expect(screen.getByText('SA')).toBeInTheDocument();
    expect(screen.getByText('读写')).toBeInTheDocument();
    expect(screen.getByText('只读')).toBeInTheDocument();

    const checkboxes = screen.getAllByRole('checkbox');
    expect(checkboxes).toHaveLength(2);
    await user.click(checkboxes[1]);
    expect(screen.getByRole('group', { name: '成员账号 (1)' })).toBeInTheDocument();
    expect(checkboxes[1]).toBeChecked();

    await user.click(saveBtn);
    expect(onSave).toHaveBeenCalledTimes(1);
  });

  it('renders edit mode title, empty accounts fallback, and blocks actions while saving', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onSave = vi.fn().mockResolvedValue(undefined);

    render(
      <PoolEditorModal
        editingPool={makeDraft({ id: 'pool-1', name: '主力池' })}
        accounts={[]}
        saving={true}
        onChange={vi.fn()}
        onToggleMember={vi.fn()}
        onSave={onSave}
        onClose={onClose}
      />
    );

    expect(screen.getByRole('heading', { name: '编辑号池 - 主力池' })).toBeInTheDocument();
    expect(screen.getByText('暂无可选账号，请先添加 OAuth 或批量导入 SA')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '取消' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '保存中...' })).toBeDisabled();

    await user.click(screen.getByRole('button', { name: '关闭弹窗' }));
    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();
    expect(onSave).not.toHaveBeenCalled();
  });

  it('closes on cancel and Escape when not saving', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <PoolEditorModal
        editingPool={makeDraft({ name: '测试池' })}
        accounts={[]}
        saving={false}
        onChange={vi.fn()}
        onToggleMember={vi.fn()}
        onSave={vi.fn().mockResolvedValue(undefined)}
        onClose={onClose}
      />
    );

    await user.click(screen.getByRole('button', { name: '取消' }));
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it('shows inline role=alert error on invalid name and confirms dirty cancel inside ConfirmProvider', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <ConfirmProvider>
        <PoolEditorModal
          editingPool={makeDraft({ name: '' })}
          accounts={[]}
          dirty
          saving={false}
          fieldErrors={{ name: '请填写号池名称' }}
          onChange={vi.fn()}
          onToggleMember={vi.fn()}
          onSave={vi.fn().mockResolvedValue(undefined)}
          onClose={onClose}
        />
      </ConfirmProvider>
    );

    expect(screen.getByRole('alert')).toHaveTextContent('请填写号池名称');
    expect(screen.getByLabelText(/号池名称/)).toHaveAttribute('aria-invalid', 'true');

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onClose).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: '取消' }));
    await user.click(await screen.findByRole('button', { name: '放弃修改' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe('PoolCopySaEmailsModal', () => {
  it('splits SA emails into batches of 10, copies to clipboard, and closes modal', async () => {
    const user = userEvent.setup();
    const writeTextSpy = vi.spyOn(navigator.clipboard, 'writeText');
    const onClose = vi.fn();
    const emails = Array.from(
      { length: 12 },
      (_, idx) => `sa-${idx + 1}@proj.iam.gserviceaccount.com`
    );

    render(<PoolCopySaEmailsModal poolName="影视并发池" emails={emails} onClose={onClose} />);

    expect(
      screen.getByRole('heading', { name: '复制 SA 邮箱（每批 10 个） - 影视并发池' })
    ).toBeInTheDocument();
    expect(screen.getByText(/第 1 批（#1～#10，共 10 个）/)).toBeInTheDocument();
    expect(screen.getByText(/第 2 批（#11～#12，共 2 个）/)).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /复制全部 \(12\)/ }));
    expect(writeTextSpy).toHaveBeenCalledWith(emails.join(', '));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已复制 全部 12 个邮箱' })
    );

    const batchCopyButtons = screen.getAllByRole('button', { name: /一键复制本批/ });
    await user.click(batchCopyButtons[1]);
    expect(writeTextSpy).toHaveBeenLastCalledWith(emails.slice(10).join(', '));
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'success', text: '已复制 第 2 批 (2 个)' })
    );

    await user.click(screen.getByRole('button', { name: '关闭' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
