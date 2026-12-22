import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../../api/filemanager';
import { installFetchRouter, makeFmEntry } from '../../../test/fixtures';
import type { FmOpResult } from '../../../types';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { BatchRenameModal } from './BatchRenameModal';

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('BatchRenameModal', () => {
  it('renders accessible dialog metadata and switches across all four rename rule tabs', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const calls = installFetchRouter({
      'POST /api/fm/batch-rename/preview': (req) => [
        {
          id: 'f1',
          old_name: 'ep01.mkv',
          new_name: `renamed-${req.body.rule.mode}.mkv`,
          changed: true,
          conflict: null,
        },
      ],
    });

    render(
      <BatchRenameModal
        medium="gdrive"
        driveId="drv-1"
        items={[makeFmEntry({ id: 'f1', name: 'ep01.mkv' })]}
        onClose={onClose}
        onDone={vi.fn()}
        notify={vi.fn()}
      />
    );

    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(screen.getByText('智能批量重命名（已选 1 项 · Google Drive）')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '关闭弹窗' })).toBeInTheDocument();
    expect(screen.getByRole('tablist')).toBeInTheDocument();

    // Wait for initial episode preview
    expect(await screen.findByText('renamed-episode.mkv')).toBeInTheDocument();

    // Switch to replace / regex tab and toggle regex + case-sensitive + include-ext
    const replaceTab = screen.getByRole('tab', { name: '查找替换 / 正则' });
    await user.click(replaceTab);
    expect(replaceTab).toHaveAttribute('aria-selected', 'true');

    const findInput = screen.getByPlaceholderText('需要替换的文本');
    await user.type(findInput, 'ep');
    await user.click(screen.getByLabelText('启用正则表达式'));
    expect(screen.getByPlaceholderText(/正则表达式/)).toBeInTheDocument();
    expect(screen.getByPlaceholderText(/支持 \$1 \$2 分组引用/)).toBeInTheDocument();
    await user.click(screen.getByLabelText('区分大小写'));
    await user.click(screen.getByLabelText('同时匹配扩展名'));

    await waitFor(() => {
      const lastPreview = [...calls]
        .reverse()
        .find((c) => c.url === '/api/fm/batch-rename/preview');
      expect(lastPreview?.body.rule).toMatchObject({
        mode: 'replace',
        find: 'ep',
        use_regex: true,
        case_sensitive: true,
        include_ext: true,
      });
    });

    // Switch to affix tab and configure prefix/suffix
    const affixTab = screen.getByRole('tab', { name: '前后缀与裁剪' });
    await user.click(affixTab);
    expect(affixTab).toHaveAttribute('aria-selected', 'true');

    const affixInputs = screen.getAllByRole('textbox');
    await user.type(affixInputs[0], 'PRE_');
    await user.type(affixInputs[1], '_1080p');

    await waitFor(() => {
      const lastPreview = [...calls]
        .reverse()
        .find((c) => c.url === '/api/fm/batch-rename/preview');
      expect(lastPreview?.body.rule).toMatchObject({
        mode: 'affix',
        prefix: 'PRE_',
        suffix: '_1080p',
      });
    });

    // Switch to sequence tab
    const sequenceTab = screen.getByRole('tab', { name: '序号重排' });
    await user.click(sequenceTab);
    expect(sequenceTab).toHaveAttribute('aria-selected', 'true');

    const seqPrefixInput = screen.getByPlaceholderText('留空保留原名');
    await user.type(seqPrefixInput, 'Clip');

    await waitFor(() => {
      const lastPreview = [...calls]
        .reverse()
        .find((c) => c.url === '/api/fm/batch-rename/preview');
      expect(lastPreview?.body.rule).toMatchObject({
        mode: 'sequence',
        title: 'Clip',
      });
    });
  });

  it('displays preview errors, conflict warnings, and disables execute until valid', async () => {
    const user = userEvent.setup();
    let mode: 'error' | 'conflict' | 'clean' = 'error';

    installFetchRouter({
      'POST /api/fm/batch-rename/preview': () => {
        if (mode === 'error') {
          return new Response(JSON.stringify({ error: '无效正则表达式 syntax error' }), {
            status: 400,
            headers: { 'Content-Type': 'application/json' },
          });
        }
        if (mode === 'conflict') {
          return [
            {
              id: 'f1',
              old_name: 'a.mkv',
              new_name: 'dup.mkv',
              changed: true,
              conflict: '与现有文件重名',
            },
          ];
        }
        return [
          {
            id: 'f1',
            old_name: 'a.mkv',
            new_name: 'Clean S01E01.mkv',
            changed: true,
            conflict: null,
          },
        ];
      },
    });

    render(
      <BatchRenameModal
        medium="local"
        driveId=""
        items={[makeFmEntry({ id: 'f1', name: 'a.mkv' })]}
        onClose={vi.fn()}
        onDone={vi.fn()}
        notify={vi.fn()}
      />
    );

    expect(screen.getByText('智能批量重命名（已选 1 项 · 本地文件）')).toBeInTheDocument();
    const previewAlert = await screen.findByRole('alert');
    expect(previewAlert).toHaveTextContent(/无效正则表达式 syntax error/);
    expect(screen.getByRole('button', { name: /执行重命名/ })).toBeDisabled();

    // Trigger conflict preview
    mode = 'conflict';
    await user.type(screen.getByPlaceholderText(/例如：葬送的芙莉莲/), 'Dup');
    expect(await screen.findByText(/发现 1 处名称冲突/)).toBeInTheDocument();
    expect(screen.getByText('与现有文件重名')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /执行重命名/ })).toBeDisabled();

    // Trigger clean preview
    mode = 'clean';
    await user.type(screen.getByPlaceholderText(/例如：葬送的芙莉莲/), '2');
    expect(await screen.findByText('Clean S01E01.mkv')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /执行重命名 \(1\)/ })).toBeEnabled();
  });

  it('shows background-close label while executing and invokes callbacks upon completion', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onDone = vi.fn();
    const notify = vi.fn();

    vi.spyOn(fileManagerApi, 'fmBatchRenamePreview').mockResolvedValue([
      {
        id: 'f1',
        old_name: 'a.mkv',
        new_name: 'Show S01E01.mkv',
        changed: true,
        conflict: null,
      },
    ]);

    let resolveExec!: (res: FmOpResult) => void;
    vi.spyOn(fileManagerApi, 'fmBatchRenameExecute').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveExec = resolve;
        })
    );

    render(
      <BatchRenameModal
        medium="local"
        driveId=""
        items={[makeFmEntry({ id: 'f1', name: 'a.mkv' })]}
        onClose={onClose}
        onDone={onDone}
        notify={notify}
      />
    );

    const execBtn = await screen.findByRole('button', { name: /执行重命名 \(1\)/ });
    await waitFor(() => expect(execBtn).toBeEnabled());

    await user.click(execBtn);
    expect(screen.getByRole('button', { name: '后台运行并关闭' })).toBeInTheDocument();
    expect(execBtn).toBeDisabled();

    resolveExec({ succeeded: 1, failed: 0, messages: [], errors: [] });

    await waitFor(() => {
      expect(notify).toHaveBeenCalledWith('success', '已批量重命名 1 个项目');
      expect(onDone).toHaveBeenCalledTimes(1);
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it('disables execute immediately during the 180ms debounce window while keeping prior rows visible', async () => {
    vi.useFakeTimers();
    const previewSpy = vi
      .spyOn(fileManagerApi, 'fmBatchRenamePreview')
      .mockResolvedValueOnce([
        {
          id: 'f1',
          old_name: 'a.mkv',
          new_name: 'Show S01E01.mkv',
          changed: true,
          conflict: null,
        },
      ])
      .mockResolvedValueOnce([
        {
          id: 'f1',
          old_name: 'a.mkv',
          new_name: 'Updated S01E01.mkv',
          changed: true,
          conflict: null,
        },
      ]);
    const executeSpy = vi.spyOn(fileManagerApi, 'fmBatchRenameExecute');

    render(
      <BatchRenameModal
        medium="local"
        driveId=""
        items={[makeFmEntry({ id: 'f1', name: 'a.mkv' })]}
        onClose={vi.fn()}
        onDone={vi.fn()}
        notify={vi.fn()}
      />
    );

    const execBtn = screen.getByRole('button', { name: /执行重命名/ });
    expect(execBtn).toBeDisabled();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });

    expect(screen.getByText('Show S01E01.mkv')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /执行重命名 \(1\)/ })).toBeEnabled();

    // Edit rule -> execute disables immediately before the 180ms debounce expires, keeping prior row visible
    fireEvent.change(screen.getByPlaceholderText(/例如：葬送的芙莉莲/), {
      target: { value: 'Updated' },
    });

    expect(screen.getByText('Show S01E01.mkv')).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent('正在生成重命名预览');
    expect(screen.getByRole('button', { name: /执行重命名 \(1\)/ })).toBeDisabled();
    expect(previewSpy).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole('button', { name: /执行重命名 \(1\)/ }));
    expect(executeSpy).not.toHaveBeenCalled();

    // After 180ms debounce expires, fresh preview renders and re-enables execute
    await act(async () => {
      await vi.advanceTimersByTimeAsync(180);
    });

    expect(previewSpy).toHaveBeenCalledTimes(2);
    expect(screen.getByText('Updated S01E01.mkv')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /执行重命名 \(1\)/ })).toBeEnabled();
  });

  it('associates form controls with labels and passes axe-core', async () => {
    installFetchRouter({
      'POST /api/fm/batch-rename/preview': () => [
        {
          id: 'f1',
          old_name: 'ep01.mkv',
          new_name: 'Show S01E01.mkv',
          changed: true,
          conflict: null,
        },
      ],
    });

    render(
      <BatchRenameModal
        medium="gdrive"
        driveId="drv-1"
        items={[makeFmEntry({ id: 'f1', name: 'ep01.mkv' })]}
        onClose={vi.fn()}
        onDone={vi.fn()}
        notify={vi.fn()}
      />
    );

    expect(await screen.findByText('Show S01E01.mkv')).toBeInTheDocument();
    expect(screen.getByLabelText('剧名（留空自动提取）')).toBeInTheDocument();
    expect(screen.getByLabelText('季号 (S)')).toBeInTheDocument();

    const results = await axe.run(screen.getByRole('dialog'), {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports visual chip template builder with presets, manual overrides, and stacked diff preview', async () => {
    const user = userEvent.setup();
    const longOld = '「凭你也想讨伐魔王？」被勇者小队逐出队伍，只好在王都自在过活 S01E01.mkv';
    const longNew =
      '「凭你也想讨伐魔王？」被勇者小队逐出队伍，只好在王都自在过活 (2025) - S01E01.BDRip.mkv';
    const calls = installFetchRouter({
      'POST /api/fm/batch-rename/preview': () => [
        {
          id: 'f1',
          old_name: longOld,
          new_name: longNew,
          changed: true,
          conflict: null,
        },
      ],
    });

    render(
      <BatchRenameModal
        medium="gdrive"
        driveId="drv-1"
        items={[makeFmEntry({ id: 'f1', name: longOld })]}
        onClose={vi.fn()}
        onDone={vi.fn()}
        notify={vi.fn()}
      />
    );

    const templateTab = screen.getByRole('tab', { name: '积木模板' });
    await user.click(templateTab);
    expect(templateTab).toHaveAttribute('aria-selected', 'true');

    await user.click(screen.getByRole('button', { name: '电影标准' }));
    const yearInput = screen.getByLabelText('年份');
    await user.type(yearInput, '2025');
    const customInput = screen.getByLabelText('自定义占位符');
    await user.type(customInput, 'BDRip');

    await waitFor(() => {
      const lastPreview = [...calls]
        .reverse()
        .find((c) => c.url === '/api/fm/batch-rename/preview');
      expect(lastPreview?.body.rule.mode).toBe('template');
      expect(lastPreview?.body.rule.season).toBeNull();
      expect(Array.isArray(lastPreview?.body.rule.template_tokens)).toBe(true);
      expect(lastPreview?.body.rule.field_overrides).toMatchObject({
        year: '2025',
        custom: 'BDRip',
      });
    });

    expect(await screen.findByText(longNew)).toBeInTheDocument();
    expect(screen.getByText('原')).toBeInTheDocument();
    expect(screen.getByText('新')).toBeInTheDocument();

    const results = await axe.run(screen.getByRole('dialog'), {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('closes only the variable popover on Escape without closing BatchRenameModal', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    installFetchRouter({
      'POST /api/fm/batch-rename/preview': () => [
        {
          id: 'f1',
          old_name: 'Show S02E05.mkv',
          new_name: 'Show - S02E05.mkv',
          changed: true,
          conflict: null,
        },
      ],
    });

    render(
      <BatchRenameModal
        medium="local"
        driveId=""
        items={[makeFmEntry({ id: 'f1', name: 'Show S02E05.mkv' })]}
        onClose={onClose}
        onDone={vi.fn()}
        notify={vi.fn()}
      />
    );

    await user.click(screen.getByRole('tab', { name: '积木模板' }));
    const insertTrigger = screen.getByRole('button', { name: /插入变量/ });
    await user.click(insertTrigger);
    expect(insertTrigger).toHaveAttribute('aria-expanded', 'true');

    await user.keyboard('{Escape}');
    expect(insertTrigger).toHaveAttribute('aria-expanded', 'false');
    expect(insertTrigger).toHaveFocus();
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });

  it('confirms dirty close when idle and allows immediate background close while executing', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    vi.spyOn(fileManagerApi, 'fmBatchRenamePreview').mockResolvedValue([
      {
        id: 'f1',
        old_name: 'a.mkv',
        new_name: 'Show S01E01.mkv',
        changed: true,
        conflict: null,
      },
    ]);

    let resolveExec!: (res: FmOpResult) => void;
    vi.spyOn(fileManagerApi, 'fmBatchRenameExecute').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveExec = resolve;
        })
    );

    render(
      <ConfirmProvider>
        <BatchRenameModal
          medium="local"
          driveId=""
          items={[makeFmEntry({ id: 'f1', name: 'a.mkv' })]}
          onClose={onClose}
          onDone={vi.fn()}
          notify={vi.fn()}
        />
      </ConfirmProvider>
    );

    await user.type(screen.getByPlaceholderText(/例如：葬送的芙莉莲/), 'Frieren');
    const execBtn = await screen.findByRole('button', { name: /执行重命名 \(1\)/ });
    await waitFor(() => expect(execBtn).toBeEnabled());

    await user.keyboard('{Escape}');
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onClose).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onClose).not.toHaveBeenCalled();

    await user.click(execBtn);
    const bgCloseBtn = screen.getByRole('button', { name: '后台运行并关闭' });
    await user.click(bgCloseBtn);
    expect(screen.queryByRole('heading', { name: '放弃未保存的修改？' })).not.toBeInTheDocument();
    expect(onClose).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolveExec({ succeeded: 1, failed: 0, messages: [], errors: [] });
      await Promise.resolve();
    });
  });
});
