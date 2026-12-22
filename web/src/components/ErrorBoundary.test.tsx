import type { ReactElement } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ErrorBoundary } from './ErrorBoundary';

function ThrowingChild({ error }: { error: unknown }): ReactElement {
  throw error;
}

describe('ErrorBoundary', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('renders normal children when no error is thrown', () => {
    render(
      <ErrorBoundary>
        <div data-testid="healthy-content">正常渲染内容</div>
      </ErrorBoundary>
    );

    expect(screen.getByTestId('healthy-content')).toHaveTextContent('正常渲染内容');
    expect(screen.queryByText('界面发生意外错误')).not.toBeInTheDocument();
  });

  it('renders fallback UI with error details and logs error when a child throws', () => {
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});

    render(
      <ErrorBoundary>
        <ThrowingChild error={new Error('渲染节点数据异常')} />
      </ErrorBoundary>
    );

    expect(screen.getByRole('heading', { name: '界面发生意外错误' })).toBeInTheDocument();
    expect(
      screen.getByText('StrmFlow 渲染过程中遇到异常。您可以尝试恢复界面或刷新页面。')
    ).toBeInTheDocument();
    expect(screen.getByText('渲染节点数据异常')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '重试渲染' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '刷新页面' })).toBeInTheDocument();

    expect(consoleErrorSpy).toHaveBeenCalledWith(
      '[StrmFlow ErrorBoundary]',
      expect.any(Error),
      expect.any(String)
    );
  });

  it('falls back to default message for empty Error messages and non-Error thrown values', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});

    const { unmount } = render(
      <ErrorBoundary>
        <ThrowingChild error={new Error('')} />
      </ErrorBoundary>
    );
    expect(screen.getByText('界面渲染发生未预期异常')).toBeInTheDocument();
    unmount();

    render(
      <ErrorBoundary>
        <ThrowingChild error="字符串异常详情" />
      </ErrorBoundary>
    );
    expect(screen.getByText('字符串异常详情')).toBeInTheDocument();
  });

  it('displays dynamic-import / chunk load error recovery messaging and action controls', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});

    const chunkError = new TypeError(
      'Failed to fetch dynamically imported module: https://strm.example.com/assets/WorkflowsPanel-abc123.js'
    );

    render(
      <ErrorBoundary>
        <ThrowingChild error={chunkError} />
      </ErrorBoundary>
    );

    expect(screen.getByRole('heading', { name: '界面发生意外错误' })).toBeInTheDocument();
    expect(screen.getByText(/Failed to fetch dynamically imported module/)).toBeInTheDocument();
    expect(screen.getByText(/您可以尝试恢复界面或刷新页面/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '重试渲染' })).toBeEnabled();
    expect(screen.getByRole('button', { name: '刷新页面' })).toBeEnabled();
  });

  it('resets error state and recovers children when clicking 重试渲染', async () => {
    const user = userEvent.setup();
    vi.spyOn(console, 'error').mockImplementation(() => {});

    let shouldThrow = true;
    function FlakyChild() {
      if (shouldThrow) {
        throw new Error('临时渲染故障');
      }
      return <div>恢复后的正常界面</div>;
    }

    render(
      <ErrorBoundary>
        <FlakyChild />
      </ErrorBoundary>
    );

    expect(screen.getByText('临时渲染故障')).toBeInTheDocument();

    shouldThrow = false;
    await user.click(screen.getByRole('button', { name: '重试渲染' }));

    expect(screen.getByText('恢复后的正常界面')).toBeInTheDocument();
    expect(screen.queryByText('界面发生意外错误')).not.toBeInTheDocument();
  });

  it('invokes window.location.reload when clicking 刷新页面', async () => {
    const user = userEvent.setup();
    vi.spyOn(console, 'error').mockImplementation(() => {});

    const originalLocation = window.location;
    const reloadSpy = vi.fn();
    Object.defineProperty(window, 'location', {
      value: { ...originalLocation, reload: reloadSpy },
      configurable: true,
      writable: true,
    });

    try {
      render(
        <ErrorBoundary>
          <ThrowingChild error={new Error('Loading chunk 42 failed')} />
        </ErrorBoundary>
      );

      // Chunk load errors trigger one automatic reload when outside the cooldown window
      expect(reloadSpy).toHaveBeenCalledTimes(1);
      reloadSpy.mockClear();

      await user.click(screen.getByRole('button', { name: '刷新页面' }));
      expect(reloadSpy).toHaveBeenCalledTimes(1);
    } finally {
      Object.defineProperty(window, 'location', {
        value: originalLocation,
        configurable: true,
        writable: true,
      });
    }
  });

  it('renders panel-scoped fallback card without min-h-dvh and resets when resetKey changes', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});

    const { rerender } = render(
      <ErrorBoundary scope="panel" resetKey="tasks">
        <ThrowingChild error={new Error('任务面板渲染异常')} />
      </ErrorBoundary>
    );

    const alertBox = screen.getByRole('alert');
    expect(alertBox.className).not.toContain('min-h-dvh');
    expect(screen.getByRole('heading', { level: 2, name: '当前面板加载或渲染失败' })).toBeVisible();
    expect(screen.getByText('任务面板渲染异常')).toBeInTheDocument();

    rerender(
      <ErrorBoundary scope="panel" resetKey="dashboard">
        <div data-testid="recovered-panel">仪表盘内容</div>
      </ErrorBoundary>
    );

    expect(screen.getByTestId('recovered-panel')).toHaveTextContent('仪表盘内容');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });
});
