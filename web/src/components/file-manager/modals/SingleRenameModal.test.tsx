import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { SingleRenameModal } from './SingleRenameModal';

function SingleRenameHarness({
  originalName = 'Movie.2024.mkv',
  initialDraft = 'Movie.2024.mkv',
  busy = false,
  error,
  onSubmit = vi.fn(),
  onClose = vi.fn(),
}: {
  originalName?: string;
  initialDraft?: string;
  busy?: boolean;
  error?: React.ReactNode;
  onSubmit?: (e: React.FormEvent) => void;
  onClose?: () => void;
}) {
  const [draft, setDraft] = useState(initialDraft);
  return (
    <ConfirmProvider>
      <SingleRenameModal
        originalName={originalName}
        draft={draft}
        busy={busy}
        error={error}
        onDraftChange={setDraft}
        onSubmit={onSubmit}
        onClose={onClose}
      />
    </ConfirmProvider>
  );
}

describe('SingleRenameModal', () => {
  it('closes immediately when clean and confirms dirty close while preserving inline validation errors on continue', async () => {
    const user = userEvent.setup();
    const onCloseClean = vi.fn();

    const { unmount } = render(<SingleRenameHarness onClose={onCloseClean} />);
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.queryByRole('heading', { name: '放弃未保存的修改？' })).not.toBeInTheDocument();
    expect(onCloseClean).toHaveBeenCalledTimes(1);
    unmount();

    const onCloseDirty = vi.fn();
    const onSubmit = vi.fn((e: React.FormEvent) => e.preventDefault());
    render(<SingleRenameHarness onSubmit={onSubmit} onClose={onCloseDirty} />);

    const input = screen.getByLabelText(/新名称/);
    await user.clear(input);
    await user.type(input, '   ');

    await user.click(screen.getByRole('button', { name: '确定' }));
    expect(onSubmit).not.toHaveBeenCalled();
    expect(screen.getByRole('alert')).toHaveTextContent('请输入新名称');

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onCloseDirty).not.toHaveBeenCalled();
    expect(input).toHaveValue('   ');
    expect(screen.getByRole('alert')).toHaveTextContent('请输入新名称');

    await user.keyboard('{Escape}');
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '放弃修改' }));
    expect(onCloseDirty).toHaveBeenCalledTimes(1);
  });

  it('disables header close and footer buttons while busy and ignores Escape', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <SingleRenameHarness
        originalName="Movie.mkv"
        initialDraft="Movie.Renamed.mkv"
        busy={true}
        onClose={onClose}
      />
    );

    expect(screen.getByRole('button', { name: '关闭弹窗' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '取消' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '确定' })).toBeDisabled();

    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.queryByRole('heading', { name: '放弃未保存的修改？' })).not.toBeInTheDocument();
  });

  it('rejects unchanged name, submits CJK/Unicode name after clearing error, renders external error, and passes axe-core', async () => {
    const user = userEvent.setup();
    const onSubmit = vi.fn((e: React.FormEvent) => e.preventDefault());

    render(
      <SingleRenameHarness
        originalName="进击的巨人.mkv"
        initialDraft="进击的巨人.mkv"
        error="目标名称已存在"
        onSubmit={onSubmit}
      />
    );

    const dialog = screen.getByRole('dialog');
    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
    expect(screen.getByText('目标名称已存在')).toBeInTheDocument();

    const input = screen.getByLabelText(/新名称/);
    await user.click(screen.getByRole('button', { name: '确定' }));
    expect(onSubmit).not.toHaveBeenCalled();
    expect(screen.getByText('新名称不能与原名称相同')).toBeInTheDocument();
    expect(input).toHaveAttribute('aria-invalid', 'true');

    await user.clear(input);
    await user.type(input, '进击的巨人【完结篇】.mkv');
    expect(input).not.toHaveAttribute('aria-invalid', 'true');

    await user.click(screen.getByRole('button', { name: '确定' }));
    expect(onSubmit).toHaveBeenCalledTimes(1);
  });
});
