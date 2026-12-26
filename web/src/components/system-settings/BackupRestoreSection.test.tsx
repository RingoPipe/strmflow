import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeConfig } from '../../test/fixtures';
import { TooltipProvider } from '../ui/Tooltip';
import { getToasts } from '../../stores/toastStore';
import { BackupRestoreSection } from './BackupRestoreSection';

describe('BackupRestoreSection', () => {
  it('exports JSON backup with expected filename and revokes Blob URL', async () => {
    const user = userEvent.setup();
    const draft = makeConfig();
    const onRestoreConfig = vi.fn(async () => {});

    const origCreate = URL.createObjectURL;
    const origRevoke = URL.revokeObjectURL;
    const createMock = vi.fn(() => 'blob:backup-url');
    const revokeMock = vi.fn();
    Object.defineProperty(URL, 'createObjectURL', {
      value: createMock,
      configurable: true,
      writable: true,
    });
    Object.defineProperty(URL, 'revokeObjectURL', {
      value: revokeMock,
      configurable: true,
      writable: true,
    });

    let clickedDownload = '';
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
      this: HTMLAnchorElement
    ) {
      clickedDownload = this.download;
    });

    try {
      const { container } = render(
        <TooltipProvider>
          <BackupRestoreSection draft={draft} onRestoreConfig={onRestoreConfig} />
        </TooltipProvider>
      );

      expect(
        screen.getByText('导出自动移除密码、API Key、Bot Token、Webhook 密钥及敏感请求头。')
      ).toBeInTheDocument();
      expect(
        screen.getByText('当前实例恢复时留空密钥自动保留；新实例导入后需补填凭证。')
      ).toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: /导出 JSON 配置文件/ }));
      expect(createMock).toHaveBeenCalledTimes(1);
      expect(clickSpy).toHaveBeenCalledTimes(1);
      expect(clickedDownload).toMatch(/^strmflow-config-\d{4}-\d{2}-\d{2}\.json$/);
      expect(revokeMock).toHaveBeenCalledWith('blob:backup-url');

      const axeResults = await axe.run(
        { include: [container], exclude: [['input[type="file"]']] },
        {
          rules: { 'color-contrast': { enabled: false } },
        }
      );
      expect(axeResults.violations).toEqual([]);
    } finally {
      Object.defineProperty(URL, 'createObjectURL', {
        value: origCreate,
        configurable: true,
        writable: true,
      });
      Object.defineProperty(URL, 'revokeObjectURL', {
        value: origRevoke,
        configurable: true,
        writable: true,
      });
      clickSpy.mockRestore();
    }
  });

  it('restores valid JSON backup, reports malformed JSON, and surfaces restore errors', async () => {
    const user = userEvent.setup();
    const onRestoreConfig = vi.fn(async () => {});
    const validPayload = makeConfig({
      server: { ...makeConfig().server, public_url: 'https://restored.example.com' },
    });

    render(
      <TooltipProvider>
        <BackupRestoreSection draft={makeConfig()} onRestoreConfig={onRestoreConfig} />
      </TooltipProvider>
    );

    const fileInput = document.querySelector('input[type="file"]') as HTMLInputElement;

    // Valid JSON upload
    const validFile = new File([JSON.stringify(validPayload)], 'backup.json', {
      type: 'application/json',
    });
    await user.upload(fileInput, validFile);
    await waitFor(() => {
      expect(onRestoreConfig).toHaveBeenCalledWith(validPayload);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '配置已恢复' })
    );

    // Malformed JSON upload
    const badFile = new File(['{broken'], 'bad.json', { type: 'application/json' });
    await user.upload(fileInput, badFile);
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: expect.any(String) })
      );
    });
    expect(onRestoreConfig).toHaveBeenCalledTimes(1);

    // Restore rejection error
    onRestoreConfig.mockRejectedValueOnce(new Error('校验失败'));
    const validFile2 = new File([JSON.stringify(validPayload)], 'backup2.json', {
      type: 'application/json',
    });
    await user.upload(fileInput, validFile2);
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '校验失败' })
      );
    });

    // Non-object JSON payload is rejected before calling onRestoreConfig
    const arrayFile = new File(['[1, 2, 3]'], 'array.json', { type: 'application/json' });
    await user.upload(fileInput, arrayFile);
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '配置文件必须是有效的 JSON 对象' })
      );
    });
    expect(onRestoreConfig).toHaveBeenCalledTimes(2);

    // Empty file list change is a no-op
    fireEvent.change(fileInput, { target: { files: [] } });
    expect(onRestoreConfig).toHaveBeenCalledTimes(2);

    // Clicking the visible restore button triggers the hidden file input
    const inputClickSpy = vi.spyOn(fileInput, 'click').mockImplementation(() => {});
    try {
      await user.click(screen.getByRole('button', { name: /选择 JSON 文件恢复/ }));
      expect(inputClickSpy).toHaveBeenCalledTimes(1);
    } finally {
      inputClickSpy.mockRestore();
    }
  });

  it('sanitizes unsaved draft secrets during export and guards FileReader errors and in-flight restores', async () => {
    const user = userEvent.setup();
    const exportedBlobs: Blob[] = [];
    const origCreate = URL.createObjectURL;
    const origRevoke = URL.revokeObjectURL;
    Object.defineProperty(URL, 'createObjectURL', {
      value: vi.fn((blob: Blob) => {
        exportedBlobs.push(blob);
        return 'blob:sanitized-backup';
      }),
      configurable: true,
      writable: true,
    });
    Object.defineProperty(URL, 'revokeObjectURL', {
      value: vi.fn(),
      configurable: true,
      writable: true,
    });
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});

    const secretDraft = makeConfig({
      auth: {
        enabled: true,
        username: 'admin',
        password: 'unsaved-password',
        api_token: 'unsaved-token',
      },
      server: {
        ...makeConfig().server,
        gd_webhook_secret: 'unsaved-webhook-secret',
      },
      google: {
        ...makeConfig().google,
        proxy_url: 'http://user:pass@127.0.0.1:7890',
      },
    });

    let resolveRestore!: () => void;
    const onRestoreConfig = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveRestore = resolve;
        })
    );

    try {
      const { rerender } = render(
        <TooltipProvider>
          <BackupRestoreSection draft={secretDraft} onRestoreConfig={onRestoreConfig} />
        </TooltipProvider>
      );

      await user.click(screen.getByRole('button', { name: /导出 JSON 配置文件/ }));
      expect(exportedBlobs).toHaveLength(1);
      const blobText = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result));
        reader.onerror = () => reject(new Error('failed to read blob'));
        reader.readAsText(exportedBlobs[0]);
      });
      const exportedJson = JSON.parse(blobText);
      expect(exportedJson.auth.password).toBe('');
      expect(exportedJson.auth.api_token).toBe('');
      expect(exportedJson.server.gd_webhook_secret).toBe('');
      expect(exportedJson.google.proxy_url).toBe('http://127.0.0.1:7890');
      expect(screen.getByRole('status')).toHaveTextContent('配置文件已导出');

      const fileInput = document.querySelector('input[type="file"]') as HTMLInputElement;
      const validFile = new File([JSON.stringify(makeConfig())], 'backup.json', {
        type: 'application/json',
      });
      await user.upload(fileInput, validFile);

      await waitFor(() => {
        expect(screen.getByRole('button', { name: /恢复中/ })).toBeDisabled();
      });
      expect(screen.getByRole('button', { name: /恢复中/ })).toHaveAttribute('aria-busy', 'true');

      // Second upload while restore is in flight is ignored
      await user.upload(fileInput, validFile);
      expect(onRestoreConfig).toHaveBeenCalledTimes(1);

      resolveRestore();
      await waitFor(() => {
        expect(screen.getByRole('button', { name: /选择 JSON 文件恢复/ })).toBeEnabled();
      });

      // FileReader error surfaces toast and clears busy state
      const readAsTextSpy = vi
        .spyOn(FileReader.prototype, 'readAsText')
        .mockImplementation(function (this: FileReader) {
          this.onerror?.(new ProgressEvent('error') as ProgressEvent<FileReader>);
        });
      try {
        rerender(
          <TooltipProvider>
            <BackupRestoreSection draft={secretDraft} onRestoreConfig={onRestoreConfig} />
          </TooltipProvider>
        );
        const errorFile = new File(['{}'], 'error.json', { type: 'application/json' });
        await user.upload(fileInput, errorFile);
        expect(getToasts()).toContainEqual(
          expect.objectContaining({ type: 'error', text: '读取配置文件失败' })
        );
        expect(screen.getByRole('button', { name: /选择 JSON 文件恢复/ })).toBeEnabled();
      } finally {
        readAsTextSpy.mockRestore();
      }
    } finally {
      Object.defineProperty(URL, 'createObjectURL', {
        value: origCreate,
        configurable: true,
        writable: true,
      });
      Object.defineProperty(URL, 'revokeObjectURL', {
        value: origRevoke,
        configurable: true,
        writable: true,
      });
      clickSpy.mockRestore();
    }
  });

  it('rejects oversized files, rejects invalid backup schemas, and aborts FileReader on unmount', async () => {
    const user = userEvent.setup();
    const onRestoreConfig = vi.fn(async () => {});

    const { unmount } = render(
      <TooltipProvider>
        <BackupRestoreSection draft={makeConfig()} onRestoreConfig={onRestoreConfig} />
      </TooltipProvider>
    );

    const fileInput = document.querySelector('input[type="file"]') as HTMLInputElement;

    // Oversized file (> 10 MB)
    const bigFile = new File(['{}'], 'huge.json', { type: 'application/json' });
    Object.defineProperty(bigFile, 'size', { value: 11 * 1024 * 1024 });
    await user.upload(fileInput, bigFile);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '配置文件过大（最大支持 10 MB）' })
    );
    expect(onRestoreConfig).not.toHaveBeenCalled();

    // JSON object missing auth/server
    const incompleteFile = new File([JSON.stringify({ foo: 'bar' })], 'incomplete.json', {
      type: 'application/json',
    });
    await user.upload(fileInput, incompleteFile);
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '配置文件缺少必要的 auth 或 server 字段' })
      );
    });
    expect(onRestoreConfig).not.toHaveBeenCalled();

    // Pending FileReader is aborted cleanly on unmount
    const abortSpy = vi.spyOn(FileReader.prototype, 'abort');
    const readAsTextSpy = vi.spyOn(FileReader.prototype, 'readAsText').mockImplementation(() => {});
    try {
      const pendingFile = new File([JSON.stringify(makeConfig())], 'pending.json', {
        type: 'application/json',
      });
      await user.upload(fileInput, pendingFile);
      unmount();
      expect(abortSpy).toHaveBeenCalledTimes(1);
    } finally {
      readAsTextSpy.mockRestore();
      abortSpy.mockRestore();
    }
  });
});
