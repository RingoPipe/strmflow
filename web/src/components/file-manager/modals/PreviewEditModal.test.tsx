import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../../api/filemanager';
import { makeFmEntry } from '../../../test/fixtures';
import type { FmPreviewResp } from '../../../types/filemanager';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { PreviewEditModal } from './PreviewEditModal';
import { getToasts } from '../../../stores/toastStore';

function makePreviewResp(overrides: Partial<FmPreviewResp> = {}): FmPreviewResp {
  return {
    name: 'movie.nfo',
    path: '/data/strm/movie.nfo',
    preview_kind: 'text',
    ext: '.nfo',
    size: 512,
    editable: true,
    content: '<movie><title>Inception</title></movie>',
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('PreviewEditModal', () => {
  it('renders loading state, editable text preview, dirty save gating, saving lock, and error handling', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onSaved = vi.fn();

    let resolvePreview!: (res: FmPreviewResp) => void;
    vi.spyOn(fileManagerApi, 'fmPreview').mockImplementationOnce(
      () =>
        new Promise<FmPreviewResp>((resolve) => {
          resolvePreview = resolve;
        })
    );

    let resolveSave!: (res: { ok: boolean }) => void;
    const saveSpy = vi
      .spyOn(fileManagerApi, 'fmSaveContent')
      .mockRejectedValueOnce(new Error('磁盘写入失败'))
      .mockImplementationOnce(
        () =>
          new Promise<{ ok: boolean }>((resolve) => {
            resolveSave = resolve;
          })
      );

    render(
      <PreviewEditModal
        medium="local"
        driveId=""
        item={makeFmEntry({
          id: '/data/strm/movie.nfo',
          name: 'movie.nfo',
          path: '/data/strm/movie.nfo',
          ext: '.nfo',
        })}
        readOnly={false}
        onClose={onClose}
        onSaved={onSaved}
      />
    );

    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(screen.getByText('文件预览 · movie.nfo')).toBeInTheDocument();
    const loadingStatus = screen.getByRole('status');
    expect(loadingStatus).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByText('正在加载文件内容...')).toHaveClass('sr-only');
    expect(dialog.querySelectorAll('.skeleton-shimmer').length).toBeGreaterThan(0);

    resolvePreview(makePreviewResp());

    const textarea = await screen.findByRole('textbox');
    expect(textarea).toHaveValue('<movie><title>Inception</title></movie>');
    expect(textarea).not.toHaveAttribute('readonly');

    const saveBtn = screen.getByRole('button', { name: /保存修改/ });
    expect(saveBtn).toBeDisabled();

    // Edit content -> save enabled
    await user.clear(textarea);
    await user.type(textarea, '<movie><title>Interstellar</title></movie>');
    expect(saveBtn).toBeEnabled();

    // First save fails -> notifies error and stays open
    await user.click(saveBtn);
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '磁盘写入失败' })
      );
    });
    expect(onClose).not.toHaveBeenCalled();
    expect(onSaved).not.toHaveBeenCalled();

    // Second save stays pending -> buttons disabled & close blocked
    await user.click(saveBtn);
    expect(saveBtn).toBeDisabled();
    expect(screen.getByRole('button', { name: '关闭' })).toBeDisabled();
    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();

    resolveSave({ ok: true });

    await waitFor(() => {
      expect(saveSpy).toHaveBeenLastCalledWith({
        medium: 'local',
        drive_id: '',
        item_id: '/data/strm/movie.nfo',
        content: '<movie><title>Interstellar</title></movie>',
      });
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '已保存 movie.nfo' })
      );
      expect(onSaved).toHaveBeenCalledTimes(1);
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it('renders error alert when preview request fails', async () => {
    vi.spyOn(fileManagerApi, 'fmPreview').mockRejectedValueOnce(new Error('文件不存在'));

    render(
      <PreviewEditModal
        medium="local"
        driveId=""
        item={makeFmEntry({ id: 'missing', name: 'missing.nfo', path: '/data/missing.nfo' })}
        readOnly={false}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />
    );

    expect(await screen.findByText('文件不存在')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /保存修改/ })).not.toBeInTheDocument();
  });

  it('renders .strm target status banners and respects read-only protection', async () => {
    vi.spyOn(fileManagerApi, 'fmPreview').mockResolvedValueOnce(
      makePreviewResp({
        name: 'Show.strm',
        path: '/data/strm/Show.strm',
        ext: '.strm',
        size: 128,
        editable: true,
        content: 'http://127.0.0.1:19798/Show.mkv',
        strm_target_exists: true,
        strm_target_note: '目标文件存在且可访问',
      })
    );

    const { unmount } = render(
      <PreviewEditModal
        medium="gdrive"
        driveId="drv-1"
        item={makeFmEntry({ id: 's1', name: 'Show.strm', path: '/Show.strm', ext: '.strm' })}
        readOnly={true}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />
    );

    expect(await screen.findByText('目标文件存在且可访问')).toBeInTheDocument();
    expect(screen.getByText('当前网盘账号处于只读保护状态，仅支持查看。')).toBeInTheDocument();
    const textarea = screen.getByRole('textbox');
    expect(textarea).toHaveAttribute('readonly');
    expect(textarea).toHaveAttribute('rows', '6');
    expect(screen.queryByRole('button', { name: /保存修改/ })).not.toBeInTheDocument();
    unmount();

    // Missing STRM target with fallback note and non-editable file
    vi.spyOn(fileManagerApi, 'fmPreview').mockResolvedValueOnce(
      makePreviewResp({
        name: 'Broken.strm',
        path: '/data/strm/Broken.strm',
        ext: '.strm',
        size: 64,
        editable: false,
        content: '/mnt/missing.mkv',
        strm_target_exists: false,
        strm_target_note: null,
      })
    );

    render(
      <PreviewEditModal
        medium="local"
        driveId=""
        item={makeFmEntry({ id: 's2', name: 'Broken.strm', path: '/data/strm/Broken.strm' })}
        readOnly={false}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />
    );

    expect(await screen.findByText('STRM 媒体索引文件')).toBeInTheDocument();
    expect(screen.getByRole('textbox')).toHaveAttribute('readonly');
    expect(screen.queryByText(/只读保护状态/)).not.toBeInTheDocument();
  });

  it('renders image preview with raw URL and binary fallback card', async () => {
    vi.spyOn(fileManagerApi, 'fmPreview').mockResolvedValueOnce(
      makePreviewResp({
        name: 'poster.jpg',
        path: '/data/strm/poster.jpg',
        preview_kind: 'image',
        ext: '.jpg',
        size: 2048,
        editable: false,
        content: '',
      })
    );

    const { unmount } = render(
      <PreviewEditModal
        medium="gdrive"
        driveId="drv-1"
        item={makeFmEntry({ id: 'img-1', name: 'poster.jpg', path: '/poster.jpg', ext: '.jpg' })}
        readOnly={false}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />
    );

    const img = await screen.findByRole('img', { name: 'poster.jpg' });
    expect(img).toHaveAttribute('src', '/api/fm/raw?medium=gdrive&item_id=img-1&drive_id=drv-1');
    expect(screen.getByText('JPG 图片')).toBeInTheDocument();
    expect(screen.getByText('大小：2.0 KB')).toBeInTheDocument();
    unmount();

    vi.spyOn(fileManagerApi, 'fmPreview').mockResolvedValueOnce(
      makePreviewResp({
        name: 'archive.bin',
        path: '/data/strm/archive.bin',
        preview_kind: 'binary',
        ext: '.bin',
        size: 4096,
        editable: false,
        content: '',
      })
    );

    render(
      <PreviewEditModal
        medium="local"
        driveId=""
        item={makeFmEntry({ id: 'bin-1', name: 'archive.bin', path: '/data/strm/archive.bin' })}
        readOnly={false}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />
    );

    expect(await screen.findByText('archive.bin')).toBeInTheDocument();
    expect(screen.getByText('类型：.bin · 大小：4.0 KB')).toBeInTheDocument();
    expect(screen.getByText('该文件为二进制格式，暂不支持在线文本编辑。')).toBeInTheDocument();
  });

  it('confirms before discarding unsaved text edits inside ConfirmProvider', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    vi.spyOn(fileManagerApi, 'fmPreview').mockResolvedValueOnce(makePreviewResp());

    render(
      <ConfirmProvider>
        <PreviewEditModal
          medium="local"
          driveId=""
          item={makeFmEntry({ id: '/data/strm/movie.nfo', name: 'movie.nfo', ext: '.nfo' })}
          readOnly={false}
          onClose={onClose}
          onSaved={vi.fn()}
        />
      </ConfirmProvider>
    );

    const textarea = await screen.findByRole('textbox');
    await user.type(textarea, ' edited');

    await user.click(screen.getByRole('button', { name: '关闭' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onClose).not.toHaveBeenCalled();

    await user.keyboard('{Escape}');
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '放弃修改' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('aborts in-flight preview requests on item switch or unmount and ignores AbortError', async () => {
    const signals: Array<AbortSignal | undefined> = [];
    let rejectFirst!: (err: unknown) => void;
    let resolveSecond!: (res: FmPreviewResp) => void;

    vi.spyOn(fileManagerApi, 'fmPreview')
      .mockImplementationOnce((_params, opts) => {
        signals.push(opts?.signal);
        return new Promise<FmPreviewResp>((_resolve, reject) => {
          rejectFirst = reject;
        });
      })
      .mockImplementationOnce((_params, opts) => {
        signals.push(opts?.signal);
        return new Promise<FmPreviewResp>((resolve) => {
          resolveSecond = resolve;
        });
      });

    const firstItem = makeFmEntry({ id: 'item-1', name: 'first.nfo', path: '/data/first.nfo' });
    const secondItem = makeFmEntry({ id: 'item-2', name: 'second.nfo', path: '/data/second.nfo' });

    const { rerender, unmount } = render(
      <PreviewEditModal
        medium="local"
        driveId=""
        item={firstItem}
        readOnly={false}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />
    );

    expect(signals[0]?.aborted).toBe(false);

    rerender(
      <PreviewEditModal
        medium="local"
        driveId=""
        item={secondItem}
        readOnly={false}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />
    );

    expect(signals[0]?.aborted).toBe(true);
    expect(signals[1]?.aborted).toBe(false);

    const abortErr = new Error('The operation was aborted.');
    abortErr.name = 'AbortError';
    rejectFirst(abortErr);

    resolveSecond(
      makePreviewResp({
        name: 'second.nfo',
        path: '/data/second.nfo',
        content: '<movie><title>Second</title></movie>',
      })
    );

    expect(await screen.findByRole('textbox')).toHaveValue('<movie><title>Second</title></movie>');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();

    unmount();
    expect(signals[1]?.aborted).toBe(true);
  });

  it('clears save error banner on subsequent CJK edit and renders binary fallback with missing ext', async () => {
    const user = userEvent.setup();
    vi.spyOn(fileManagerApi, 'fmPreview').mockResolvedValueOnce(
      makePreviewResp({
        name: '进击的巨人.nfo',
        path: '/data/strm/进击的巨人.nfo',
        content: '<title>进击的巨人</title>',
      })
    );
    vi.spyOn(fileManagerApi, 'fmSaveContent').mockRejectedValueOnce(new Error('权限不足'));

    const { unmount } = render(
      <PreviewEditModal
        medium="local"
        driveId=""
        item={makeFmEntry({
          id: '/data/strm/进击的巨人.nfo',
          name: '进击的巨人.nfo',
          path: '/data/strm/进击的巨人.nfo',
          ext: '.nfo',
        })}
        readOnly={false}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />
    );

    const textarea = await screen.findByRole('textbox');
    await user.type(textarea, ' 完结篇');
    await user.click(screen.getByRole('button', { name: /保存修改/ }));
    expect(await screen.findByText('权限不足')).toBeInTheDocument();

    // Typing again clears the inline save error banner
    await user.type(textarea, '!');
    expect(screen.queryByText('权限不足')).not.toBeInTheDocument();
    unmount();

    vi.spyOn(fileManagerApi, 'fmPreview').mockResolvedValueOnce(
      makePreviewResp({
        name: '无扩展名二进制',
        path: '/data/strm/无扩展名二进制',
        preview_kind: 'binary',
        ext: '',
        size: 0,
        editable: false,
        content: '',
      })
    );

    render(
      <PreviewEditModal
        medium="local"
        driveId=""
        item={makeFmEntry({
          id: '/data/strm/无扩展名二进制',
          name: '无扩展名二进制',
          path: '/data/strm/无扩展名二进制',
          ext: '',
        })}
        readOnly={false}
        onClose={vi.fn()}
        onSaved={vi.fn()}
      />
    );

    expect(await screen.findByText('无扩展名二进制')).toBeInTheDocument();
    expect(screen.getByText(/类型：未知/)).toBeInTheDocument();
    expect(screen.getByText(/大小：0 B/)).toBeInTheDocument();
  });

  it('skips onClose when unmounted during pending save and passes axe-core', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onSaved = vi.fn();
    let resolveSave!: (res: { ok: boolean }) => void;

    vi.spyOn(fileManagerApi, 'fmPreview').mockResolvedValueOnce(makePreviewResp());
    vi.spyOn(fileManagerApi, 'fmSaveContent').mockImplementationOnce(
      () =>
        new Promise<{ ok: boolean }>((resolve) => {
          resolveSave = resolve;
        })
    );

    const { unmount } = render(
      <PreviewEditModal
        medium="local"
        driveId=""
        item={makeFmEntry({
          id: '/data/strm/movie.nfo',
          name: 'movie.nfo',
          path: '/data/strm/movie.nfo',
          ext: '.nfo',
        })}
        readOnly={false}
        onClose={onClose}
        onSaved={onSaved}
      />
    );

    const textarea = await screen.findByRole('textbox');
    const results = await axe.run(screen.getByRole('dialog'), {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    await user.type(textarea, ' updated');
    await user.click(screen.getByRole('button', { name: /保存修改/ }));

    unmount();
    resolveSave({ ok: true });
    await Promise.resolve();

    expect(onSaved).toHaveBeenCalledTimes(1);
    expect(onClose).not.toHaveBeenCalled();
  });
});
