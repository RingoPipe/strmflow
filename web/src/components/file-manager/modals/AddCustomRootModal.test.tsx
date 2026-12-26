import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../../api/filemanager';
import { getToasts } from '../../../stores/toastStore';
import type { FileManagerRoot } from '../../../types/config';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { AddCustomRootModal } from './AddCustomRootModal';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('AddCustomRootModal', () => {
  it('closes immediately when untouched and confirms dirty close after editing name or path', async () => {
    const user = userEvent.setup();
    const onCloseClean = vi.fn();

    const { unmount } = render(
      <ConfirmProvider>
        <AddCustomRootModal onClose={onCloseClean} onAdded={vi.fn()} />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.queryByRole('heading', { name: '放弃未保存的修改？' })).not.toBeInTheDocument();
    expect(onCloseClean).toHaveBeenCalledTimes(1);
    unmount();

    const onCloseDirty = vi.fn();
    render(
      <ConfirmProvider>
        <AddCustomRootModal onClose={onCloseDirty} onAdded={vi.fn()} />
      </ConfirmProvider>
    );

    const nameInput = screen.getByPlaceholderText('例如：下载目录 / 媒体库');
    const pathInput = screen.getByPlaceholderText('/Media 或 /data');

    await user.type(nameInput, '动漫库');
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onCloseDirty).not.toHaveBeenCalled();
    expect(nameInput).toHaveValue('动漫库');

    await user.clear(nameInput);
    await user.clear(pathInput);
    await user.type(pathInput, '/data/anime');

    await user.keyboard('{Escape}');
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(pathInput).toHaveValue('/data/anime');

    await user.click(screen.getByRole('button', { name: '关闭弹窗' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '放弃修改' }));
    expect(onCloseDirty).toHaveBeenCalledTimes(1);
  });

  it('disables header close and footer buttons while saving and closes on success', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onAdded = vi.fn();

    let resolveAdd!: (value: FileManagerRoot) => void;
    vi.spyOn(fileManagerApi, 'fmAddRoot').mockImplementation(
      () =>
        new Promise<FileManagerRoot>((resolve) => {
          resolveAdd = resolve;
        })
    );

    render(
      <ConfirmProvider>
        <AddCustomRootModal onClose={onClose} onAdded={onAdded} />
      </ConfirmProvider>
    );

    await user.type(screen.getByPlaceholderText('例如：下载目录 / 媒体库'), '下载目录');
    await user.click(screen.getByRole('button', { name: '添加' }));

    expect(screen.getByRole('button', { name: '关闭弹窗' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '取消' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '添加' })).toBeDisabled();

    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.queryByRole('heading', { name: '放弃未保存的修改？' })).not.toBeInTheDocument();

    await act(async () => {
      resolveAdd({ id: 'root-1', name: '下载目录', path: '/Media' });
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(onAdded).toHaveBeenCalledTimes(1);
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it('validates blank path, surfaces and clears submit errors, handles CJK paths, and passes axe-core', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onAdded = vi.fn();

    const addSpy = vi
      .spyOn(fileManagerApi, 'fmAddRoot')
      .mockRejectedValueOnce(new Error('目录不存在'))
      .mockResolvedValueOnce({ id: 'root-cjk', name: '', path: '/媒体库/动漫' });

    render(
      <ConfirmProvider>
        <AddCustomRootModal onClose={onClose} onAdded={onAdded} />
      </ConfirmProvider>
    );

    const dialog = screen.getByRole('dialog');
    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    const pathInput = screen.getByPlaceholderText('/Media 或 /data');
    await user.clear(pathInput);
    await user.type(pathInput, '   ');
    await user.click(screen.getByRole('button', { name: '添加' }));

    expect(addSpy).not.toHaveBeenCalled();
    expect(screen.getByRole('alert')).toHaveTextContent('请填写容器内绝对路径');
    expect(pathInput).toHaveAttribute('aria-invalid', 'true');

    await user.clear(pathInput);
    await user.type(pathInput, ' /媒体库/动漫 ');
    expect(pathInput).not.toHaveAttribute('aria-invalid', 'true');

    await user.click(screen.getByRole('button', { name: '添加' }));
    expect(await screen.findByText('目录不存在')).toBeInTheDocument();
    expect(onAdded).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();

    // Editing name clears the previous submit error banner
    const nameInput = screen.getByPlaceholderText('例如：下载目录 / 媒体库');
    await user.type(nameInput, ' ');
    expect(screen.queryByText('目录不存在')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '添加' }));
    await waitFor(() => {
      expect(addSpy).toHaveBeenLastCalledWith('', '/媒体库/动漫');
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '已添加本地目录「/媒体库/动漫」' })
      );
      expect(onAdded).toHaveBeenCalledTimes(1);
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });
});
