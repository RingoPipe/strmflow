import { useState } from 'react';
import { act, fireEvent, render, renderHook, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { ConfirmProvider } from '../components/ui/ConfirmDialog';
import { UnsavedChangesProvider } from './UnsavedChangesProvider';
import {
  type UnsavedGuardOptions,
  useUnsavedChanges,
  useUnsavedChangesGuard,
} from './useUnsavedChangesGuard';

function GuardedPanel({ dirty, options }: { dirty: boolean; options?: UnsavedGuardOptions }) {
  useUnsavedChangesGuard(dirty, options);
  return null;
}

function Harness({
  initialDirtyA = false,
  initialDirtyB = false,
  optionsA,
}: {
  initialDirtyA?: boolean;
  initialDirtyB?: boolean;
  optionsA?: UnsavedGuardOptions;
}) {
  const [dirtyA, setDirtyA] = useState(initialDirtyA);
  const [dirtyB, setDirtyB] = useState(initialDirtyB);
  const [showA, setShowA] = useState(true);
  const [leaveResult, setLeaveResult] = useState<string>('idle');
  const { hasUnsavedChanges, confirmLeave } = useUnsavedChanges();

  return (
    <div>
      <span data-testid="dirty-flag">{String(hasUnsavedChanges)}</span>
      <span data-testid="leave-result">{leaveResult}</span>
      {showA && <GuardedPanel dirty={dirtyA} options={optionsA} />}
      <GuardedPanel dirty={dirtyB} options={{ label: '通知管道' }} />
      <button type="button" onClick={() => setDirtyA((v) => !v)}>
        toggle-a
      </button>
      <button type="button" onClick={() => setDirtyB((v) => !v)}>
        toggle-b
      </button>
      <button type="button" onClick={() => setShowA(false)}>
        unmount-a
      </button>
      <button
        type="button"
        onClick={async () => {
          const ok = await confirmLeave();
          setLeaveResult(ok ? 'allowed' : 'blocked');
        }}
      >
        try-leave
      </button>
    </div>
  );
}

describe('useUnsavedChangesGuard', () => {
  it('throws when useUnsavedChanges is called outside UnsavedChangesProvider', () => {
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      expect(() => renderHook(() => useUnsavedChanges())).toThrow(
        'useUnsavedChanges must be used within an UnsavedChangesProvider'
      );
    } finally {
      consoleErrorSpy.mockRestore();
    }
  });

  it('aggregates dirty state across multiple panels, cleans up on unmount, and manages beforeunload', () => {
    render(
      <ConfirmProvider>
        <UnsavedChangesProvider>
          <Harness initialDirtyA={false} initialDirtyB={false} optionsA={{ label: '系统设置' }} />
        </UnsavedChangesProvider>
      </ConfirmProvider>
    );

    expect(screen.getByTestId('dirty-flag')).toHaveTextContent('false');

    // Clean state: beforeunload is not prevented
    const cleanEvent = new Event('beforeunload', { cancelable: true }) as BeforeUnloadEvent;
    window.dispatchEvent(cleanEvent);
    expect(cleanEvent.defaultPrevented).toBe(false);

    // Mark both panels dirty
    fireEvent.click(screen.getByText('toggle-a'));
    fireEvent.click(screen.getByText('toggle-b'));
    expect(screen.getByTestId('dirty-flag')).toHaveTextContent('true');

    // Dirty state: beforeunload is prevented
    const dirtyEvent = new Event('beforeunload', { cancelable: true }) as BeforeUnloadEvent;
    window.dispatchEvent(dirtyEvent);
    expect(dirtyEvent.defaultPrevented).toBe(true);

    // Unmounting A keeps dirty true because B is still dirty
    fireEvent.click(screen.getByText('unmount-a'));
    expect(screen.getByTestId('dirty-flag')).toHaveTextContent('true');

    // Clearing B turns dirty back to false and removes beforeunload listener
    fireEvent.click(screen.getByText('toggle-b'));
    expect(screen.getByTestId('dirty-flag')).toHaveTextContent('false');

    const afterCleanEvent = new Event('beforeunload', { cancelable: true }) as BeforeUnloadEvent;
    window.dispatchEvent(afterCleanEvent);
    expect(afterCleanEvent.defaultPrevented).toBe(false);
  });

  it('bypasses dialog when clean and resolves confirmLeave based on ConfirmDialog interaction', async () => {
    render(
      <ConfirmProvider>
        <UnsavedChangesProvider>
          <Harness initialDirtyA={false} optionsA={{ label: '系统设置' }} />
        </UnsavedChangesProvider>
      </ConfirmProvider>
    );

    // Clean -> resolves true immediately without opening dialog
    await act(async () => {
      fireEvent.click(screen.getByText('try-leave'));
    });
    expect(screen.getByTestId('leave-result')).toHaveTextContent('allowed');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

    // Dirty -> opens dialog with panel label, cancel resolves false
    fireEvent.click(screen.getByText('toggle-a'));
    fireEvent.click(screen.getByText('try-leave'));
    expect(await screen.findByText('离开当前页面？')).toBeInTheDocument();
    expect(
      screen.getByText('系统设置中有未保存的修改。如果现在切换页面，这些修改将会丢失。')
    ).toBeInTheDocument();

    await act(async () => {
      fireEvent.click(screen.getByText('留在当前页'));
    });
    expect(screen.getByTestId('leave-result')).toHaveTextContent('blocked');

    // Dirty -> confirm resolves true
    fireEvent.click(screen.getByText('try-leave'));
    await screen.findByText('放弃修改并离开');
    await act(async () => {
      fireEvent.click(screen.getByText('放弃修改并离开'));
    });
    expect(screen.getByTestId('leave-result')).toHaveTextContent('allowed');
  });

  it('supports custom dialog options in confirmLeave', async () => {
    render(
      <ConfirmProvider>
        <UnsavedChangesProvider>
          <Harness
            initialDirtyA
            optionsA={{
              title: '自定义离开标题',
              message: '自定义未保存提示',
              confirmLabel: '确认放弃',
              cancelLabel: '继续编辑',
              danger: false,
            }}
          />
        </UnsavedChangesProvider>
      </ConfirmProvider>
    );

    fireEvent.click(screen.getByText('try-leave'));
    expect(await screen.findByText('自定义离开标题')).toBeInTheDocument();
    expect(screen.getByText('自定义未保存提示')).toBeInTheDocument();
    expect(screen.getByText('继续编辑')).toBeInTheDocument();

    await act(async () => {
      fireEvent.click(screen.getByText('确认放弃'));
    });
    expect(screen.getByTestId('leave-result')).toHaveTextContent('allowed');
  });

  it('registers and cleans up standalone beforeunload listener when rendered without provider', () => {
    const { rerender, unmount } = renderHook(({ dirty }) => useUnsavedChangesGuard(dirty), {
      initialProps: { dirty: false },
    });

    const ev1 = new Event('beforeunload', { cancelable: true }) as BeforeUnloadEvent;
    window.dispatchEvent(ev1);
    expect(ev1.defaultPrevented).toBe(false);

    rerender({ dirty: true });
    const ev2 = new Event('beforeunload', { cancelable: true }) as BeforeUnloadEvent;
    window.dispatchEvent(ev2);
    expect(ev2.defaultPrevented).toBe(true);

    unmount();
    const ev3 = new Event('beforeunload', { cancelable: true }) as BeforeUnloadEvent;
    window.dispatchEvent(ev3);
    expect(ev3.defaultPrevented).toBe(false);
  });

  it('uses the remaining dirty panel options in confirmLeave after another dirty panel becomes clean', async () => {
    render(
      <ConfirmProvider>
        <UnsavedChangesProvider>
          <Harness initialDirtyA={true} initialDirtyB={true} optionsA={{ label: '系统设置' }} />
        </UnsavedChangesProvider>
      </ConfirmProvider>
    );

    // Clear panel A so only panel B ('通知管道') remains dirty
    fireEvent.click(screen.getByText('toggle-a'));
    expect(screen.getByTestId('dirty-flag')).toHaveTextContent('true');

    fireEvent.click(screen.getByText('try-leave'));
    expect(
      await screen.findByText('通知管道中有未保存的修改。如果现在切换页面，这些修改将会丢失。')
    ).toBeInTheDocument();

    await act(async () => {
      fireEvent.click(screen.getByText('放弃修改并离开'));
    });
    expect(screen.getByTestId('leave-result')).toHaveTextContent('allowed');
  });
});
