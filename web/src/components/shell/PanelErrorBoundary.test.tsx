import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { PanelErrorBoundary } from './PanelErrorBoundary';

function ThrowingChild({ thrown }: { thrown: unknown }): never {
  throw thrown;
}

describe('PanelErrorBoundary', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('renders children normally when no error is thrown', () => {
    render(
      <PanelErrorBoundary activeTab="tasks" panelLabel="同步任务" onGoDashboard={vi.fn()}>
        <div data-testid="healthy-panel">OK</div>
      </PanelErrorBoundary>
    );

    expect(screen.getByTestId('healthy-panel')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('falls back to default message for empty Error and non-Error thrown values', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});

    const { unmount } = render(
      <PanelErrorBoundary activeTab="drives" panelLabel="网盘列表" onGoDashboard={vi.fn()}>
        <ThrowingChild thrown={new Error('')} />
      </PanelErrorBoundary>
    );

    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('网盘列表 加载失败');
    expect(alert).toHaveTextContent('模块渲染或资源加载发生未预期异常');
    unmount();

    const { unmount: unmountString } = render(
      <PanelErrorBoundary activeTab="drives" panelLabel="网盘列表" onGoDashboard={vi.fn()}>
        <ThrowingChild thrown="plain string crash" />
      </PanelErrorBoundary>
    );
    expect(screen.getByRole('alert')).toHaveTextContent('plain string crash');
    unmountString();

    render(
      <PanelErrorBoundary activeTab="drives" panelLabel="网盘列表" onGoDashboard={vi.fn()}>
        <ThrowingChild thrown="" />
      </PanelErrorBoundary>
    );
    expect(screen.getByRole('alert')).toHaveTextContent('模块渲染或资源加载发生未预期异常');
  });

  it('invokes onError, onRetry, onGoDashboard, and window.location.reload with accessible markup', async () => {
    const user = userEvent.setup();
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const onError = vi.fn();
    const onRetry = vi.fn();
    const onGoDashboard = vi.fn();
    const reloadSpy = vi.fn();

    const originalLocation = window.location;
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...originalLocation, reload: reloadSpy },
    });

    let shouldThrow = true;
    function FlakyPanel() {
      if (shouldThrow) {
        throw new Error('render exploded');
      }
      return <div data-testid="recovered-panel">Recovered</div>;
    }

    try {
      const { container } = render(
        <PanelErrorBoundary
          activeTab="tasks"
          panelLabel="同步任务"
          onError={onError}
          onRetry={onRetry}
          onGoDashboard={onGoDashboard}
        >
          <FlakyPanel />
        </PanelErrorBoundary>
      );

      expect(onError).toHaveBeenCalledTimes(1);
      const alert = screen.getByRole('alert');
      expect(alert).toHaveAttribute('aria-labelledby', 'panel-error-title-tasks');
      expect(screen.getByText('render exploded')).toBeInTheDocument();

      const axeResults = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(axeResults.violations).toEqual([]);

      await user.click(screen.getByRole('button', { name: '刷新页面' }));
      expect(reloadSpy).toHaveBeenCalledTimes(1);

      await user.click(screen.getByRole('button', { name: '返回仪表盘' }));
      expect(onGoDashboard).toHaveBeenCalledTimes(1);

      shouldThrow = false;
      await user.click(screen.getByRole('button', { name: '重试加载' }));
      expect(onRetry).toHaveBeenCalledTimes(1);
      expect(screen.getByTestId('recovered-panel')).toBeInTheDocument();
    } finally {
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: originalLocation,
      });
    }
  });

  it('triggers retry instead of onGoDashboard when already on dashboard tab', async () => {
    const user = userEvent.setup();
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const onRetry = vi.fn();
    const onGoDashboard = vi.fn();
    let shouldThrow = true;

    function FlakyDashboard() {
      if (shouldThrow) {
        throw new Error('dashboard crash');
      }
      return <div data-testid="dashboard-recovered">Dashboard OK</div>;
    }

    render(
      <PanelErrorBoundary
        activeTab="dashboard"
        panelLabel="仪表盘"
        onRetry={onRetry}
        onGoDashboard={onGoDashboard}
      >
        <FlakyDashboard />
      </PanelErrorBoundary>
    );

    shouldThrow = false;
    await user.click(screen.getByRole('button', { name: '返回仪表盘' }));

    expect(onGoDashboard).not.toHaveBeenCalled();
    expect(onRetry).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId('dashboard-recovered')).toBeInTheDocument();
  });

  it('normalizes whitespace, plain-object, and null-prototype errors safely', () => {
    expect(PanelErrorBoundary.getDerivedStateFromError(new Error('   ')).errorMessage).toBe(
      '模块渲染或资源加载发生未预期异常'
    );
    expect(PanelErrorBoundary.getDerivedStateFromError('  custom text  ').errorMessage).toBe(
      'custom text'
    );
    expect(
      PanelErrorBoundary.getDerivedStateFromError({ message: '  object error  ' }).errorMessage
    ).toBe('object error');
    expect(PanelErrorBoundary.getDerivedStateFromError({}).errorMessage).toBe(
      '模块渲染或资源加载发生未预期异常'
    );
    expect(PanelErrorBoundary.getDerivedStateFromError(Object.create(null)).errorMessage).toBe(
      '模块渲染或资源加载发生未预期异常'
    );
    expect(PanelErrorBoundary.getDerivedStateFromError(null).errorMessage).toBe(
      '模块渲染或资源加载发生未预期异常'
    );
  });

  it('isolates throwing onError/onRetry callbacks, falls back blank panelLabel, and resets on activeTab change', async () => {
    const user = userEvent.setup();
    vi.spyOn(console, 'error').mockImplementation(() => {});

    let shouldThrow = true;
    function FlakyPanel() {
      if (shouldThrow) {
        throw { message: 'object payload crash' };
      }
      return <div data-testid="recovered-by-prop">Recovered</div>;
    }

    const { rerender } = render(
      <PanelErrorBoundary
        activeTab="tasks"
        panelLabel="   "
        onError={() => {
          throw new Error('onError boom');
        }}
        onRetry={() => {
          throw new Error('onRetry boom');
        }}
        onGoDashboard={vi.fn()}
      >
        <FlakyPanel />
      </PanelErrorBoundary>
    );

    expect(
      screen.getByRole('heading', { level: 2, name: '当前模块 加载失败' })
    ).toBeInTheDocument();
    expect(screen.getByText('object payload crash')).toBeInTheDocument();

    // Retry still recovers even if onRetry throws.
    shouldThrow = false;
    await user.click(screen.getByRole('button', { name: '重试加载' }));
    expect(screen.getByTestId('recovered-by-prop')).toBeInTheDocument();

    // Trigger another crash and verify changing activeTab resets error state without unmounting.
    shouldThrow = true;
    rerender(
      <PanelErrorBoundary activeTab="tasks" panelLabel="同步任务" onGoDashboard={vi.fn()}>
        <FlakyPanel />
      </PanelErrorBoundary>
    );
    expect(screen.getByRole('alert')).toBeInTheDocument();

    shouldThrow = false;
    rerender(
      <PanelErrorBoundary activeTab="drives" panelLabel="网盘列表" onGoDashboard={vi.fn()}>
        <FlakyPanel />
      </PanelErrorBoundary>
    );
    expect(screen.getByTestId('recovered-by-prop')).toBeInTheDocument();
  });
});
