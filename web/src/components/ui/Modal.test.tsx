import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { useEffect, useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MODAL_EXIT_DURATION_MS } from '../../hooks/useAnimatedPresence';
import { UnsavedChangesProvider } from '../../hooks/UnsavedChangesProvider';
import { useUnsavedChanges } from '../../hooks/useUnsavedChangesGuard';
import { ConfirmProvider } from './ConfirmDialog';
import { LazyModalPresence } from './LazyModalPresence';
import { Modal } from './Modal';

describe('Modal', () => {
  it('renders ARIA dialog semantics, heading title, body, footer, and passes axe checks', async () => {
    const onClose = vi.fn();

    render(
      <Modal
        open
        title="编辑同步配置"
        widthCls="max-w-lg"
        closeLabel="关闭配置弹窗"
        onClose={onClose}
        footer={<button type="button">保存配置</button>}
      >
        <p>弹窗正文内容</p>
      </Modal>
    );

    const dialog = screen.getByRole('dialog', { name: '编辑同步配置' });
    expect(dialog).toBeInTheDocument();
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(dialog).toHaveClass('max-w-lg', 'rounded-xl');
    expect(screen.getByRole('heading', { level: 2, name: '编辑同步配置' })).toBeInTheDocument();
    expect(screen.getByText('弹窗正文内容')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '保存配置' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '关闭配置弹窗' })).toBeInTheDocument();

    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false }, 'heading-order': { enabled: true } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports optional headingLevel override and passes heading-order checks with nested h3 content', async () => {
    render(
      <Modal open title="主配置弹窗" headingLevel="h3" onClose={vi.fn()}>
        <h4>子分组</h4>
        <p>表单内容</p>
      </Modal>
    );

    const dialog = screen.getByRole('dialog', { name: '主配置弹窗' });
    expect(screen.getByRole('heading', { level: 3, name: '主配置弹窗' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 4, name: '子分组' })).toBeInTheDocument();

    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false }, 'heading-order': { enabled: true } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders an assertive AlertBanner at the top of dialog body when error prop is provided', async () => {
    render(
      <Modal open title="保存设置" error="服务器拒绝了该配置" onClose={vi.fn()}>
        <p>表单内容</p>
      </Modal>
    );

    const dialog = screen.getByRole('dialog', { name: '保存设置' });
    const alert = screen.getByRole('alert');
    expect(dialog).toContainElement(alert);
    expect(alert).toHaveTextContent('服务器拒绝了该配置');

    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('does not render dialog content when open is false', () => {
    render(
      <Modal open={false} title="隐藏弹窗" onClose={vi.fn()}>
        <p>不可见内容</p>
      </Modal>
    );

    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.queryByText('不可见内容')).not.toBeInTheDocument();
  });

  it('invokes onClose when clicking the close button or pressing Escape', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <Modal open title="快捷键测试" onClose={onClose}>
        <button type="button">内部按钮</button>
      </Modal>
    );

    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '关闭弹窗' }));
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it('invokes onClose on backdrop pointer-down outside, but ignores clicks inside tooltips or poppers', async () => {
    const onClose = vi.fn();

    render(
      <div>
        <div data-testid="outside-area">外部区域</div>
        <div role="tooltip" data-testid="floating-tooltip">
          提示文本
        </div>
        <div data-radix-popper-content-wrapper="" data-testid="popper-wrapper">
          <span>弹出菜单</span>
        </div>
        <Modal open title="遮罩测试" onClose={onClose}>
          <p>内容</p>
        </Modal>
      </div>
    );

    // Allow Radix DismissableLayer's setTimeout(..., 0) pointerdown listener to attach
    await new Promise((resolve) => setTimeout(resolve, 0));

    // Pointer down inside tooltip should not close modal
    fireEvent.pointerDown(screen.getByTestId('floating-tooltip'), {
      button: 0,
      ctrlKey: false,
      pointerType: 'mouse',
    });
    expect(onClose).not.toHaveBeenCalled();

    // Pointer down inside Radix popper wrapper should not close modal
    fireEvent.pointerDown(screen.getByText('弹出菜单'), {
      button: 0,
      ctrlKey: false,
      pointerType: 'mouse',
    });
    expect(onClose).not.toHaveBeenCalled();

    // Pointer down on backdrop / outside element should close modal
    fireEvent.pointerDown(screen.getByTestId('outside-area'), {
      button: 0,
      ctrlKey: false,
      pointerType: 'mouse',
    });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('binds Radix enter and exit motion classes on overlay and dialog content', () => {
    render(
      <Modal open title="动效测试" onClose={vi.fn()}>
        <p>正文</p>
      </Modal>
    );

    const dialog = screen.getByRole('dialog', { name: '动效测试' });
    expect(dialog).toHaveAttribute('data-state', 'open');
    expect(dialog).toHaveClass(
      'data-[state=open]:animate-modal-content-in',
      'data-[state=closed]:animate-modal-content-out'
    );

    const overlay = dialog.parentElement;
    expect(overlay).toHaveAttribute('data-state', 'open');
    expect(overlay).toHaveClass(
      'data-[state=open]:animate-modal-overlay-in',
      'data-[state=closed]:animate-modal-overlay-out'
    );
  });

  it('blocks dismissal while busy is true across Escape, backdrop, header close, and footer requestClose', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <ConfirmProvider>
        <div data-testid="outside-busy">外部</div>
        <Modal
          open
          title="保存中弹窗"
          dirty
          busy
          onClose={onClose}
          footer={({ requestClose }) => (
            <button type="button" onClick={requestClose}>
              取消
            </button>
          )}
        >
          <p>正在保存</p>
        </Modal>
      </ConfirmProvider>
    );

    await new Promise((resolve) => setTimeout(resolve, 0));

    expect(screen.getByRole('button', { name: '关闭弹窗' })).toBeDisabled();
    await user.keyboard('{Escape}');
    fireEvent.pointerDown(screen.getByTestId('outside-busy'), {
      button: 0,
      ctrlKey: false,
      pointerType: 'mouse',
    });
    await user.click(screen.getByRole('button', { name: '取消' }));

    expect(onClose).not.toHaveBeenCalled();
    expect(screen.queryByText('放弃未保存的修改？')).not.toBeInTheDocument();
  });

  it('confirms dismissal via ConfirmDialog when dirty, preserves edits on cancel, and closes on confirm', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    render(
      <ConfirmProvider>
        <div data-testid="outside-dirty">外部</div>
        <Modal
          open
          title="编辑配置"
          dirty
          onClose={onClose}
          footer={({ requestClose }) => (
            <button type="button" onClick={requestClose}>
              取消
            </button>
          )}
        >
          <input aria-label="配置名称" defaultValue="已修改" />
        </Modal>
      </ConfirmProvider>
    );

    await new Promise((resolve) => setTimeout(resolve, 0));

    // Escape opens ConfirmDialog; clicking keep editing preserves modal
    await user.keyboard('{Escape}');
    const confirmHeading = await screen.findByRole('heading', { name: '放弃未保存的修改？' });
    expect(confirmHeading).toBeInTheDocument();

    const confirmDialogs = screen.getAllByRole('dialog');
    const results = await axe.run(confirmDialogs[confirmDialogs.length - 1], {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByLabelText('配置名称')).toHaveValue('已修改');

    // Backdrop click also opens ConfirmDialog
    fireEvent.pointerDown(screen.getByTestId('outside-dirty'), {
      button: 0,
      ctrlKey: false,
      pointerType: 'mouse',
    });
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onClose).not.toHaveBeenCalled();

    // Footer Cancel button opens ConfirmDialog; confirming closes modal
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '放弃修改' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('closes immediately when clean even inside ConfirmProvider, and falls back safely without ConfirmProvider', async () => {
    const user = userEvent.setup();
    const onCloseClean = vi.fn();

    const { unmount } = render(
      <ConfirmProvider>
        <Modal open title="干净弹窗" dirty={false} onClose={onCloseClean}>
          <p>无修改</p>
        </Modal>
      </ConfirmProvider>
    );

    await user.keyboard('{Escape}');
    expect(onCloseClean).toHaveBeenCalledTimes(1);
    expect(screen.queryByText('放弃未保存的修改？')).not.toBeInTheDocument();
    unmount();

    const onCloseNoProvider = vi.fn();
    render(
      <Modal open title="无 Provider 脏弹窗" dirty onClose={onCloseNoProvider}>
        <p>有修改</p>
      </Modal>
    );

    await user.keyboard('{Escape}');
    expect(onCloseNoProvider).toHaveBeenCalledTimes(1);
  });

  it('registers with UnsavedChangesProvider while open and dirty', () => {
    function GuardStatus() {
      const { hasUnsavedChanges } = useUnsavedChanges();
      return <span data-testid="unsaved-flag">{String(hasUnsavedChanges)}</span>;
    }

    const { rerender } = render(
      <ConfirmProvider>
        <UnsavedChangesProvider>
          <GuardStatus />
          <Modal open dirty title="脏表单" onClose={vi.fn()}>
            <p>内容</p>
          </Modal>
        </UnsavedChangesProvider>
      </ConfirmProvider>
    );

    expect(screen.getByTestId('unsaved-flag')).toHaveTextContent('true');

    rerender(
      <ConfirmProvider>
        <UnsavedChangesProvider>
          <GuardStatus />
          <Modal open={false} dirty title="脏表单" onClose={vi.fn()}>
            <p>内容</p>
          </Modal>
        </UnsavedChangesProvider>
      </ConfirmProvider>
    );

    expect(screen.getByTestId('unsaved-flag')).toHaveTextContent('false');
  });

  it('supports optional headerIcon, subtitle, layout class overrides, and custom onEscapeKeyDown', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    let blockEscape = true;

    render(
      <Modal
        open
        title="模板工作台"
        subtitle="实时同步 · 增量变更"
        headerIcon={<span data-testid="modal-header-icon">icon</span>}
        radiusCls="rounded-none sm:rounded-2xl"
        contentClassName="studio-custom-content"
        bodyClassName="studio-custom-body"
        footerClassName="studio-custom-footer"
        onEscapeKeyDown={(event) => {
          if (blockEscape) {
            event.preventDefault();
          }
        }}
        onClose={onClose}
        footer={<button type="button">应用</button>}
      >
        <div data-testid="studio-body-child">编辑器</div>
      </Modal>
    );

    const dialog = screen.getByRole('dialog', { name: '模板工作台' });
    expect(dialog).toHaveClass('rounded-none', 'sm:rounded-2xl', 'studio-custom-content');
    expect(dialog).not.toHaveClass('rounded-xl');
    expect(screen.getByTestId('modal-header-icon')).toBeInTheDocument();
    expect(screen.getByText('实时同步 · 增量变更')).toBeInTheDocument();
    expect(screen.getByTestId('studio-body-child').parentElement).toHaveClass('studio-custom-body');
    expect(screen.getByRole('button', { name: '应用' }).parentElement).toHaveClass(
      'studio-custom-footer'
    );

    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();

    blockEscape = false;
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('restores focus to the triggering element on close even when a modal child uses React autoFocus', async () => {
    const user = userEvent.setup();

    function AutoFocusHarness() {
      const [open, setOpen] = useState(false);
      return (
        <div>
          <button type="button" onClick={() => setOpen(true)}>
            重命名
          </button>
          <Modal open={open} title="重命名项目" onClose={() => setOpen(false)}>
            <input aria-label="新名称" autoFocus defaultValue="movie.mkv" />
          </Modal>
        </div>
      );
    }

    render(<AutoFocusHarness />);

    const trigger = screen.getByRole('button', { name: '重命名' });
    await user.click(trigger);

    const input = screen.getByLabelText('新名称');
    expect(input).toHaveFocus();

    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();
  });

  it('associates subtitle with Dialog.Description via aria-describedby and passes axe', async () => {
    render(
      <Modal open title="任务详情" subtitle="用于核对同步路径与增量状态" onClose={vi.fn()}>
        <p>正文</p>
      </Modal>
    );

    const dialog = screen.getByRole('dialog', { name: '任务详情' });
    expect(dialog).toHaveAccessibleDescription('用于核对同步路径与增量状态');

    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('ignores stale dirty-confirm resolution when open turns false externally before user confirms', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    const { rerender } = render(
      <ConfirmProvider>
        <Modal open dirty title="外部关闭竞态弹窗" onClose={onClose}>
          <p>表单内容</p>
        </Modal>
      </ConfirmProvider>
    );

    await user.keyboard('{Escape}');
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();

    rerender(
      <ConfirmProvider>
        <Modal open={false} dirty title="外部关闭竞态弹窗" onClose={onClose}>
          <p>表单内容</p>
        </Modal>
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: '放弃修改' }));
    expect(onClose).not.toHaveBeenCalled();
  });
});

describe('LazyModalPresence', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('defers mounting until opened, holds mounted during exit, then unmounts and resets local state on reopen', () => {
    vi.useFakeTimers();
    const onMount = vi.fn();

    function StatefulModalChild({
      open,
      label,
      onClose,
    }: {
      open: boolean;
      label: string;
      onClose: () => void;
    }) {
      const [draft, setDraft] = useState('initial');
      return (
        <div data-testid="modal-shell" data-open={String(open)} data-label={label}>
          <Modal open={open} title={`弹窗 · ${label}`} onClose={onClose}>
            <input aria-label="草稿输入" value={draft} onChange={(e) => setDraft(e.target.value)} />
          </Modal>
        </div>
      );
    }

    function Harness({ item }: { item: { name: string } | null }) {
      return (
        <LazyModalPresence data={item}>
          {(activeItem, open) => {
            onMount(activeItem.name, open);
            return <StatefulModalChild open={open} label={activeItem.name} onClose={vi.fn()} />;
          }}
        </LazyModalPresence>
      );
    }

    const { rerender } = render(<Harness item={null} />);
    expect(onMount).not.toHaveBeenCalled();
    expect(screen.queryByTestId('modal-shell')).not.toBeInTheDocument();

    rerender(<Harness item={{ name: '媒体库A' }} />);
    expect(screen.getByRole('dialog', { name: '弹窗 · 媒体库A' })).toBeInTheDocument();
    const input = screen.getByLabelText('草稿输入');
    fireEvent.change(input, { target: { value: 'edited' } });
    expect(input).toHaveValue('edited');

    // Close modal: payload remains frozen and shell stays mounted during exit
    rerender(<Harness item={null} />);
    const exitingShell = screen.getByTestId('modal-shell');
    expect(exitingShell).toHaveAttribute('data-open', 'false');
    expect(exitingShell).toHaveAttribute('data-label', '媒体库A');

    act(() => {
      vi.advanceTimersByTime(MODAL_EXIT_DURATION_MS);
    });
    expect(screen.queryByTestId('modal-shell')).not.toBeInTheDocument();

    // Reopen modal: local state resets cleanly
    rerender(<Harness item={{ name: '媒体库B' }} />);
    expect(screen.getByRole('dialog', { name: '弹窗 · 媒体库B' })).toBeInTheDocument();
    expect(screen.getByLabelText('草稿输入')).toHaveValue('initial');
  });

  it('remounts child and resets local state on rapid true -> false -> true reopen before MODAL_EXIT_DURATION_MS elapses', () => {
    vi.useFakeTimers();
    const onMountEffect = vi.fn();

    function StatefulModalChild({
      open,
      initialValue,
      onClose,
    }: {
      open: boolean;
      initialValue: string;
      onClose: () => void;
    }) {
      const [draft, setDraft] = useState(initialValue);
      useEffect(() => {
        onMountEffect(initialValue);
      }, [initialValue]);

      return (
        <div data-testid="rapid-shell" data-open={String(open)}>
          <Modal open={open} title="快速重开弹窗" onClose={onClose}>
            <input aria-label="草稿内容" value={draft} onChange={(e) => setDraft(e.target.value)} />
          </Modal>
        </div>
      );
    }

    function BooleanHarness({ open, initialValue }: { open: boolean; initialValue: string }) {
      return (
        <LazyModalPresence open={open}>
          {(isOpen) => (
            <StatefulModalChild open={isOpen} initialValue={initialValue} onClose={vi.fn()} />
          )}
        </LazyModalPresence>
      );
    }

    const { rerender, unmount } = render(<BooleanHarness open initialValue="oauth" />);
    expect(onMountEffect).toHaveBeenCalledTimes(1);
    expect(onMountEffect).toHaveBeenLastCalledWith('oauth');

    fireEvent.change(screen.getByLabelText('草稿内容'), { target: { value: 'dirty-edit' } });
    expect(screen.getByLabelText('草稿内容')).toHaveValue('dirty-edit');

    // Close and advance less than MODAL_EXIT_DURATION_MS so mounted stays true
    rerender(<BooleanHarness open={false} initialValue="oauth" />);
    expect(screen.getByTestId('rapid-shell')).toHaveAttribute('data-open', 'false');
    act(() => {
      vi.advanceTimersByTime(Math.floor(MODAL_EXIT_DURATION_MS / 2));
    });
    expect(screen.getByTestId('rapid-shell')).toBeInTheDocument();

    // Rapid reopen before exit finishes must remount child and reset state
    rerender(<BooleanHarness open initialValue="sa" />);
    expect(screen.getByTestId('rapid-shell')).toHaveAttribute('data-open', 'true');
    expect(screen.getByLabelText('草稿内容')).toHaveValue('sa');
    expect(onMountEffect).toHaveBeenCalledTimes(2);
    expect(onMountEffect).toHaveBeenLastCalledWith('sa');

    unmount();

    // Also verify data-bound rapid reopen with the same payload resets state
    const onDataMount = vi.fn();
    function DataModalChild({ open, poolId }: { open: boolean; poolId: string }) {
      const [draft, setDraft] = useState(`pool:${poolId}`);
      useEffect(() => {
        onDataMount(poolId);
      }, [poolId]);

      return (
        <Modal open={open} title={`审计 · ${poolId}`} onClose={vi.fn()}>
          <input aria-label="审计备注" value={draft} onChange={(e) => setDraft(e.target.value)} />
        </Modal>
      );
    }

    function DataHarness({ pool }: { pool: { id: string } | null }) {
      return (
        <LazyModalPresence data={pool}>
          {(activePool, open) => <DataModalChild open={open} poolId={activePool.id} />}
        </LazyModalPresence>
      );
    }

    const dataView = render(<DataHarness pool={{ id: 'p1' }} />);
    expect(onDataMount).toHaveBeenCalledTimes(1);
    fireEvent.change(screen.getByLabelText('审计备注'), { target: { value: 'unsaved' } });
    expect(screen.getByLabelText('审计备注')).toHaveValue('unsaved');

    dataView.rerender(<DataHarness pool={null} />);
    act(() => {
      vi.advanceTimersByTime(Math.floor(MODAL_EXIT_DURATION_MS / 2));
    });
    dataView.rerender(<DataHarness pool={{ id: 'p1' }} />);
    expect(screen.getByLabelText('审计备注')).toHaveValue('pool:p1');
    expect(onDataMount).toHaveBeenCalledTimes(2);
  });

  it('applies heightCls and renders subheader outside the scrollable body with stable scrollbar gutter', () => {
    render(
      <Modal
        open
        title="多标签弹窗"
        heightCls="sm:h-[min(640px,82dvh)]"
        subheader={<div data-testid="pinned-tabs">Tab Strip</div>}
        onClose={vi.fn()}
      >
        <div data-testid="scroll-body-child">Body</div>
      </Modal>
    );

    const dialog = screen.getByRole('dialog', { name: '多标签弹窗' });
    expect(dialog).toHaveClass('sm:h-[min(640px,82dvh)]');
    const subheader = screen.getByTestId('pinned-tabs');
    const bodyChild = screen.getByTestId('scroll-body-child');
    const scrollBody = bodyChild.parentElement;
    expect(scrollBody).toHaveClass(
      'overflow-y-auto',
      '[scrollbar-gutter:stable]',
      'overscroll-contain'
    );
    expect(scrollBody?.contains(subheader)).toBe(false);
  });

  it('exposes aria-busy when busy is true and restores focus if an open Modal unmounts directly', () => {
    function DirectUnmountHarness({ mounted, busy }: { mounted: boolean; busy: boolean }) {
      return (
        <div>
          <button type="button">触发按钮</button>
          {mounted && (
            <Modal open title="直卸测试弹窗" busy={busy} onClose={vi.fn()}>
              <button type="button">弹窗内按钮</button>
            </Modal>
          )}
        </div>
      );
    }

    const { rerender } = render(<DirectUnmountHarness mounted={false} busy={false} />);
    const trigger = screen.getByRole('button', { name: '触发按钮' });
    trigger.focus();
    expect(trigger).toHaveFocus();

    rerender(<DirectUnmountHarness mounted busy />);
    const dialog = screen.getByRole('dialog', { name: '直卸测试弹窗' });
    expect(dialog).toHaveAttribute('aria-busy', 'true');

    rerender(<DirectUnmountHarness mounted={false} busy={false} />);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();
  });
});
