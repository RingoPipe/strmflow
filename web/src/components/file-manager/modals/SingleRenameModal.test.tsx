import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { SingleRenameModal } from './SingleRenameModal';

function SingleRenameHarness({
  originalName = 'Movie.2024.mkv',
  initialDraft = 'Movie.2024.mkv',
  busy = false,
  onSubmit = vi.fn(),
  onClose = vi.fn(),
}: {
  originalName?: string;
  initialDraft?: string;
  busy?: boolean;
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
});
