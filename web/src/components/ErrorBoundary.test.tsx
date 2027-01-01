import type { ReactElement } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ErrorBoundary } from './ErrorBoundary';

function ThrowingChild({ error }: { error: unknown }): ReactElement {
  throw error;
}

function mockLocationReload() {
  const originalLocation = window.location;
  const reloadSpy = vi.fn();
  Object.defineProperty(window, 'location', {
    value: { ...originalLocation, reload: reloadSpy },
    configurable: true,
    writable: true,
  });
  return {
    reloadSpy,
    restore: () => {
      Object.defineProperty(window, 'location', {
        value: originalLocation,
        configurable: true,
        writable: true,
      });
    },
  };
}

describe('ErrorBoundary', () => {
  afterEach(() => {
    window.sessionStorage.clear();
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

  it('suppresses automatic reload within the 15s chunk-reload cooldown window and ignores non-chunk errors', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const { reloadSpy, restore } = mockLocationReload();

    try {
      window.sessionStorage.setItem('strmflow_chunk_reload_at', String(Date.now()));
      const { unmount } = render(
        <ErrorBoundary>
          <ThrowingChild error={new Error('Error loading dynamically imported module: foo.js')} />
        </ErrorBoundary>
      );
      expect(reloadSpy).not.toHaveBeenCalled();
      unmount();

      window.sessionStorage.clear();
      const { unmount: unmountNonChunk } = render(
        <ErrorBoundary>
          <ThrowingChild error={new Error('普通业务渲染异常')} />
        </ErrorBoundary>
      );
      expect(reloadSpy).not.toHaveBeenCalled();
      unmountNonChunk();

      render(
        <ErrorBoundary>
          <ThrowingChild error={new Error('Importing a module script failed.')} />
        </ErrorBoundary>
      );
      expect(reloadSpy).toHaveBeenCalledTimes(1);
    } finally {
      restore();
    }
  });

  it('handles sessionStorage access errors gracefully during chunk load failure', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const storageSpy = vi.spyOn(window.sessionStorage, 'getItem').mockImplementation(() => {
      throw new DOMException('Storage disabled', 'SecurityError');
    });
    const { reloadSpy, restore } = mockLocationReload();

    try {
      render(
        <ErrorBoundary>
          <ThrowingChild error="ChunkLoadError: private browsing context" />
        </ErrorBoundary>
      );

      expect(storageSpy).toHaveBeenCalledWith('strmflow_chunk_reload_at');
      expect(reloadSpy).not.toHaveBeenCalled();
      expect(screen.getByRole('heading', { level: 1, name: '界面发生意外错误' })).toBeVisible();
      expect(screen.getByText('ChunkLoadError: private browsing context')).toBeInTheDocument();
    } finally {
      restore();
    }
  });

  it('falls back to default message for falsy non-Error thrown values and keeps error when resetKey is unchanged', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});

    const { rerender } = render(
      <ErrorBoundary scope="panel" resetKey="same-key">
        <ThrowingChild error={null} />
      </ErrorBoundary>
    );

    expect(screen.getByText('界面渲染发生未预期异常')).toBeInTheDocument();

    rerender(
      <ErrorBoundary scope="panel" resetKey="same-key">
        <div data-testid="should-not-recover">未重置</div>
      </ErrorBoundary>
    );
    expect(screen.queryByTestId('should-not-recover')).not.toBeInTheDocument();
    expect(screen.getByRole('alert')).toBeInTheDocument();
  });

  it('marks decorative icons aria-hidden and passes axe accessibility checks in page and panel scopes', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});

    const { container: pageContainer, unmount } = render(
      <ErrorBoundary scope="page">
        <ThrowingChild error={new Error('页面级渲染异常')} />
      </ErrorBoundary>
    );
    const pageIcons = pageContainer.querySelectorAll('svg');
    expect(pageIcons.length).toBeGreaterThanOrEqual(2);
    pageIcons.forEach((svg) => expect(svg).toHaveAttribute('aria-hidden', 'true'));
    const pageAxe = await axe.run(pageContainer, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(pageAxe.violations).toEqual([]);
    unmount();

    const { container: panelContainer } = render(
      <ErrorBoundary scope="panel">
        <ThrowingChild error={new Error('面板级渲染异常')} />
      </ErrorBoundary>
    );
    const panelAxe = await axe.run(panelContainer, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(panelAxe.violations).toEqual([]);
  });

  it('exposes role=alert, focuses the fallback heading, and enforces 44px mobile touch targets in page scope', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});

    render(
      <ErrorBoundary scope="page">
        <ThrowingChild error={new Error('页面崩溃')} />
      </ErrorBoundary>
    );

    expect(screen.getByRole('alert')).toBeInTheDocument();
    const heading = screen.getByRole('heading', { level: 1, name: '界面发生意外错误' });
    expect(heading).toHaveAttribute('tabindex', '-1');
    expect(heading).toHaveFocus();

    const retryBtn = screen.getByRole('button', { name: '重试渲染' });
    const reloadBtn = screen.getByRole('button', { name: '刷新页面' });
    expect(retryBtn).toHaveClass('lg:h-8', 'max-lg:min-h-[44px]', 'max-lg:min-w-[44px]');
    expect(reloadBtn).toHaveClass('lg:h-8', 'max-lg:min-h-[44px]', 'max-lg:min-w-[44px]');
  });

  it('reloads when stored chunk-reload timestamp is corrupt or ahead of current clock', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const { reloadSpy, restore } = mockLocationReload();

    try {
      window.sessionStorage.setItem('strmflow_chunk_reload_at', 'not-a-number');
      const { unmount } = render(
        <ErrorBoundary>
          <ThrowingChild error={new Error('Loading chunk 7 failed')} />
        </ErrorBoundary>
      );
      expect(reloadSpy).toHaveBeenCalledTimes(1);
      unmount();

      reloadSpy.mockClear();
      window.sessionStorage.setItem('strmflow_chunk_reload_at', String(Date.now() + 60_000));
      render(
        <ErrorBoundary>
          <ThrowingChild error={new Error('Loading chunk 8 failed')} />
        </ErrorBoundary>
      );
      expect(reloadSpy).toHaveBeenCalledTimes(1);
    } finally {
      restore();
    }
  });

  it('strips stack traces, redacts credentials, truncates long errors, and handles null-prototype or hostile thrown objects', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});

    const { unmount: unmountStack } = render(
      <ErrorBoundary>
        <ThrowingChild
          error={
            new Error(
              'Request failed for https://api.example.com/sync?token=secret123&api_key=abc with Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig\n    at SyncPanel (https://app.example.com/assets/SyncPanel.js:42:11)\n    at renderWithHooks (react-dom.js:1:2)'
            )
          }
        />
      </ErrorBoundary>
    );
    expect(
      screen.getByText(
        'Request failed for https://api.example.com/sync?token=[REDACTED]&api_key=[REDACTED] with Bearer [REDACTED]'
      )
    ).toBeInTheDocument();
    expect(screen.queryByText(/SyncPanel\.js/)).not.toBeInTheDocument();
    expect(screen.queryByText(/secret123/)).not.toBeInTheDocument();
    unmountStack();

    const { unmount: unmountWhitespace } = render(
      <ErrorBoundary>
        <ThrowingChild error={new Error('   \n  at hiddenStack (foo.js:1:1)')} />
      </ErrorBoundary>
    );
    expect(screen.getByText('界面渲染发生未预期异常')).toBeInTheDocument();
    unmountWhitespace();

    const { unmount: unmountLong } = render(
      <ErrorBoundary>
        <ThrowingChild error={new Error('A'.repeat(300))} />
      </ErrorBoundary>
    );
    expect(screen.getByText(`${'A'.repeat(240)}…`)).toBeInTheDocument();
    unmountLong();

    const nullProto = Object.create(null) as Record<string, unknown>;
    const { unmount: unmountNullProto } = render(
      <ErrorBoundary>
        <ThrowingChild error={nullProto} />
      </ErrorBoundary>
    );
    expect(screen.getByText('界面渲染发生未预期异常')).toBeInTheDocument();
    unmountNullProto();

    const hostile = Object.defineProperty({}, 'message', {
      get() {
        throw new Error('getter exploded');
      },
    });
    expect(ErrorBoundary.getDerivedStateFromError(hostile)).toEqual({
      hasError: true,
      errorMessage: '界面渲染发生未预期异常',
    });

    const plainWithMessage = { message: '对象消息异常' };
    render(
      <ErrorBoundary>
        <ThrowingChild error={plainWithMessage} />
      </ErrorBoundary>
    );
    expect(screen.getByText('对象消息异常')).toBeInTheDocument();
  });
});
