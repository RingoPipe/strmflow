import { act, fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { FmListResp, FmStorageMedium } from '../../../types/filemanager';
import { makeFmEntry, makeMedium } from '../../../test/fixtures';
import { FilePaneToolbar } from '../FilePaneToolbar';
import { FilePaneProvider } from '../context/FilePaneProvider';
import type { FilePaneController } from '../hooks/useFilePaneState';

function makeListing(overrides: Partial<FmListResp> = {}): FmListResp {
  return {
    medium: 'local',
    drive_id: '',
    current_path: '/data/strm/Movies',
    current_id: '/data/strm/Movies',
    source: 'local',
    read_only: false,
    breadcrumbs: [
      { name: '本地 STRM', path: '/data/strm', id: '/data/strm' },
      { name: 'Movies', path: '/data/strm/Movies', id: '/data/strm/Movies' },
    ],
    entries: [],
    ...overrides,
  };
}

function createMockController(overrides: Partial<FilePaneController> = {}): FilePaneController {
  const localMedium = makeMedium({
    id: 'local:/data/strm',
    medium: 'local',
    group: 'local',
    drive_id: '',
    label: '本地 STRM',
    subtitle: '/data/strm',
    root_path: '/data/strm',
    removable: false,
  });
  const mountMedium = makeMedium({
    id: 'mount:/mnt/cloud',
    medium: 'local',
    group: 'mount',
    drive_id: '',
    label: 'Rclone 挂载',
    subtitle: '/mnt/cloud',
    root_path: '/mnt/cloud',
    removable: true,
  });
  const gdriveMedium = makeMedium({
    id: 'gdrive:drv-1',
    medium: 'gdrive',
    group: 'gdrive',
    drive_id: 'drv-1',
    label: 'Media Drive',
    subtitle: 'Shared Drive',
    root_path: '/',
    read_only: false,
    account_name: 'Primary OAuth',
    account_email: 'primary@example.com',
    read_stream_summary: '读流：号池 Pool-1',
    write_stream_summary: '写流：主账号',
  });

  const activeMedium: FmStorageMedium | null =
    overrides.activeMedium !== undefined ? overrides.activeMedium : localMedium;

  const base = {
    paneLabel: '左窗格',
    isActivePane: true,
    setSelectedMediumId: vi.fn(),
    activeMedium,
    listing: makeListing(),
    loading: false,
    error: '',
    liveMode: false,
    setLiveMode: vi.fn(),
    searchMode: 'local' as const,
    setSearchMode: vi.fn(),
    searchInput: '',
    setSearchInput: vi.fn(),
    kindFilter: 'all',
    setKindFilter: vi.fn(),
    globalResults: null,
    setGlobalResults: vi.fn(),
    searchingGlobal: false,
    editingPath: false,
    setEditingPath: vi.fn(),
    pathDraft: '/data/strm/Movies',
    setPathDraft: vi.fn(),
    setShowMkdir: vi.fn(),
    setMkdirName: vi.fn(),
    setShowCompareStrm: vi.fn(),
    setShowLocalOrganize: vi.fn(),
    busyAction: false,
    loadDirectory: vi.fn().mockResolvedValue(undefined),
    refreshCurrent: vi.fn().mockResolvedValue(undefined),
    handleGlobalSearch: vi.fn().mockResolvedValue(undefined),
    readOnly: false,
    isGdrive: activeMedium?.medium === 'gdrive',
    handleGoParent: vi.fn(),
    handleNotifyRefresh: vi.fn().mockResolvedValue(undefined),
    handleRemoveCustomRoot: vi.fn().mockResolvedValue(undefined),
    localMedia: [localMedium],
    mountMedia: [mountMedium],
    gdriveMedia: [gdriveMedium],
    dropHighlight: null,
    setDropHighlight: vi.fn(),
    handleDragOverTarget: vi.fn(),
    handleDropOnTarget: vi.fn(),
  };

  return { ...base, ...overrides } as unknown as FilePaneController;
}

describe('FilePaneToolbar', () => {
  describe('root/source selector & GDrive controls', () => {
    it('renders grouped media options, pane label, and switches roots on selection', async () => {
      const user = userEvent.setup();
      const ctrl = createMockController();

      render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      expect(screen.getByText('左窗格')).toBeInTheDocument();
      const select = screen.getByLabelText('选择网盘或目录') as HTMLSelectElement;
      expect(select.value).toBe('local:/data/strm');
      expect(screen.getByRole('option', { name: '本地 STRM (/data/strm)' })).toBeInTheDocument();
      expect(screen.getByRole('option', { name: 'Rclone 挂载 (/mnt/cloud)' })).toBeInTheDocument();
      expect(
        screen.getByRole('option', { name: 'Media Drive (Shared Drive)' })
      ).toBeInTheDocument();

      await user.selectOptions(select, 'gdrive:drv-1');
      expect(ctrl.setSelectedMediumId).toHaveBeenCalledWith('gdrive:drv-1');
    });

    it('shows remove button only for removable custom roots and invokes handler', async () => {
      const user = userEvent.setup();
      const removableMedium = makeMedium({
        id: 'local:/custom',
        label: '自定义目录',
        subtitle: '/custom',
        removable: true,
      });
      const ctrl = createMockController({ activeMedium: removableMedium });

      render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      const removeBtn = screen.getByRole('button', { name: '移除该自定义快捷目录' });
      await user.click(removeBtn);
      expect(ctrl.handleRemoveCustomRoot).toHaveBeenCalledTimes(1);
    });

    it('renders GDrive status controls, live refresh, live mode toggle, and account summary bar', async () => {
      const user = userEvent.setup();
      const gdMedium = makeMedium({
        id: 'gdrive:drv-1',
        medium: 'gdrive',
        group: 'gdrive',
        drive_id: 'drv-1',
        label: 'Media Drive',
        subtitle: 'Shared Drive',
        read_only: true,
        account_name: 'Primary OAuth',
        account_email: 'primary@example.com',
        read_stream_summary: '读流：号池 Pool-1',
        write_stream_summary: '只读锁定',
      });
      const ctrl = createMockController({
        activeMedium: gdMedium,
        isGdrive: true,
        readOnly: true,
        liveMode: false,
        listing: makeListing({
          medium: 'gdrive',
          drive_id: 'drv-1',
          source: 'live_api',
          read_only: true,
          breadcrumbs: [{ name: 'Media Drive', path: '/', id: 'drv-1' }],
        }),
      });

      render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      expect(screen.getByText('只读')).toBeInTheDocument();
      expect(screen.getByText('实时 API')).toBeInTheDocument();
      expect(screen.getByText('主账号：Primary OAuth')).toBeInTheDocument();
      expect(screen.getByText('读流：号池 Pool-1')).toBeInTheDocument();
      expect(screen.getByText('只读锁定')).toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: /实时刷新/ }));
      expect(ctrl.refreshCurrent).toHaveBeenCalledWith(true);

      await user.click(screen.getByLabelText('实时模式'));
      expect(ctrl.setLiveMode).toHaveBeenCalledWith(true);
    });
  });

  describe('breadcrumb & path navigation bar', () => {
    it('renders a labeled nav landmark with ordered crumbs, aria-current, and distinct dual-pane names', async () => {
      const leftCtrl = createMockController({ paneLabel: '左窗格' });
      const rightCtrl = createMockController({ paneLabel: '右窗格' });

      const { container, rerender } = render(
        <div>
          <FilePaneProvider ctrl={leftCtrl}>
            <FilePaneToolbar />
          </FilePaneProvider>
          <FilePaneProvider ctrl={rightCtrl}>
            <FilePaneToolbar />
          </FilePaneProvider>
        </div>
      );

      const leftNav = screen.getByRole('navigation', { name: '左窗格 目录路径' });
      const rightNav = screen.getByRole('navigation', { name: '右窗格 目录路径' });

      const leftList = within(leftNav).getByRole('list');
      expect(leftList.tagName).toBe('OL');
      const leftItems = within(leftList).getAllByRole('listitem');
      expect(leftItems).toHaveLength(2);
      expect(leftItems[0].querySelector('svg')).toBeNull();
      expect(leftItems[1].querySelector('svg')).toHaveAttribute('aria-hidden', 'true');

      expect(within(leftNav).getByRole('button', { name: '本地 STRM' })).not.toHaveAttribute(
        'aria-current'
      );
      expect(within(leftNav).getByRole('button', { name: 'Movies' })).toHaveAttribute(
        'aria-current',
        'location'
      );
      expect(within(rightNav).getByRole('button', { name: 'Movies' })).toHaveAttribute(
        'aria-current',
        'location'
      );

      const dualResults = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(dualResults.violations).toEqual([]);

      const singleCtrl = createMockController({ paneLabel: undefined });
      rerender(
        <FilePaneProvider ctrl={singleCtrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );
      expect(screen.getByRole('navigation', { name: '目录路径' })).toBeInTheDocument();
    });

    it('navigates via breadcrumb buttons, parent button, and refresh button', async () => {
      const user = userEvent.setup();
      const ctrl = createMockController();

      render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      await user.click(screen.getByRole('button', { name: '返回上一级' }));
      expect(ctrl.handleGoParent).toHaveBeenCalledTimes(1);

      await user.click(screen.getByRole('button', { name: '本地 STRM' }));
      expect(ctrl.loadDirectory).toHaveBeenCalledWith(ctrl.activeMedium, {
        path: '/data/strm',
        folderId: '/data/strm',
      });

      await user.click(screen.getByRole('button', { name: '刷新当前列表' }));
      expect(ctrl.refreshCurrent).toHaveBeenCalledWith(false);
    });

    it('disables parent button at root level', () => {
      const ctrl = createMockController({
        listing: makeListing({
          breadcrumbs: [{ name: '本地 STRM', path: '/data/strm', id: '/data/strm' }],
        }),
      });

      render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );
      expect(screen.getByRole('button', { name: '返回上一级' })).toBeDisabled();
    });

    it('supports drag-over, drag-leave, and drop on breadcrumbs', () => {
      const ctrl = createMockController({
        dropHighlight: {
          targetKey: 'bc:/data/strm:/data/strm',
          label: '本地 STRM',
          action: 'move',
          sameStore: true,
        },
      });

      render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );
      const rootCrumb = screen.getByRole('button', { name: '本地 STRM' });
      expect(rootCrumb.className).toContain('ring-2 ring-emerald-500/50');

      fireEvent.dragOver(rootCrumb);
      expect(ctrl.handleDragOverTarget).toHaveBeenCalledWith(
        expect.anything(),
        'bc:/data/strm:/data/strm',
        '/data/strm',
        '/data/strm'
      );

      fireEvent.dragLeave(rootCrumb);
      expect(ctrl.setDropHighlight).toHaveBeenCalledTimes(1);

      fireEvent.drop(rootCrumb);
      expect(ctrl.handleDropOnTarget).toHaveBeenCalledWith(
        expect.anything(),
        '/data/strm',
        '/data/strm'
      );
    });

    it('toggles manual path jump and submits trimmed path for local roots only', async () => {
      const user = userEvent.setup();
      const ctrl = createMockController({
        editingPath: false,
        pathDraft: '/data/strm/Movies',
      });

      const { rerender } = render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      await user.click(screen.getByRole('button', { name: '跳转路径' }));
      expect(ctrl.setPathDraft).toHaveBeenCalledWith('/data/strm/Movies');
      expect(ctrl.setEditingPath).toHaveBeenCalledTimes(1);

      const editingCtrl = createMockController({
        editingPath: true,
        pathDraft: '  /data/strm/Series  ',
      });
      rerender(
        <FilePaneProvider ctrl={editingCtrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      const pathInput = screen.getByLabelText('输入目录路径');
      fireEvent.submit(pathInput.closest('form')!);
      expect(editingCtrl.setEditingPath).toHaveBeenCalledWith(false);
      expect(editingCtrl.loadDirectory).toHaveBeenCalledWith(editingCtrl.activeMedium, {
        path: '/data/strm/Series',
      });

      // GDrive hides manual path jump button
      const gdCtrl = createMockController({ isGdrive: true });
      rerender(
        <FilePaneProvider ctrl={gdCtrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );
      expect(screen.queryByRole('button', { name: '跳转路径' })).not.toBeInTheDocument();
    });

    it('exposes aria-expanded on path jump toggle and cancels editing on Escape while restoring focus', async () => {
      const ctrl = createMockController({
        editingPath: true,
        pathDraft: '/data/strm/Custom',
      });

      render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      const toggleBtn = screen.getByRole('button', { name: '跳转路径' });
      expect(toggleBtn).toHaveAttribute('aria-expanded', 'true');

      const pathInput = screen.getByLabelText('输入目录路径');
      pathInput.focus();
      fireEvent.keyDown(pathInput, { key: 'Escape' });

      expect(ctrl.setEditingPath).toHaveBeenCalledWith(false);
      expect(ctrl.setPathDraft).toHaveBeenCalledWith('/data/strm/Movies');
      expect(toggleBtn).toHaveFocus();
    });
  });

  describe('search, filter, and status banners', () => {
    it('switches between local filter and global search modes and updates filters', async () => {
      const user = userEvent.setup();
      const ctrl = createMockController({ searchMode: 'local', searchInput: '' });

      const { rerender } = render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      expect(screen.getByLabelText('过滤当前目录')).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: '搜索' })).not.toBeInTheDocument();

      const modeGroup = screen.getByRole('group', { name: '搜索模式' });
      expect(modeGroup).toBeInTheDocument();
      expect(screen.getByRole('button', { name: '当前筛选' })).toHaveAttribute(
        'aria-pressed',
        'true'
      );
      expect(screen.getByRole('button', { name: '全局搜索' })).toHaveAttribute(
        'aria-pressed',
        'false'
      );

      await user.click(screen.getByRole('button', { name: '全局搜索' }));
      expect(ctrl.setSearchMode).toHaveBeenCalledWith('global');

      await user.selectOptions(screen.getByLabelText('按文件类型筛选'), 'video');
      expect(ctrl.setKindFilter).toHaveBeenCalledWith('video');

      const globalCtrl = createMockController({
        searchMode: 'global',
        searchInput: 'Inception',
      });
      rerender(
        <FilePaneProvider ctrl={globalCtrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      expect(screen.getByRole('button', { name: '当前筛选' })).toHaveAttribute(
        'aria-pressed',
        'false'
      );
      expect(screen.getByRole('button', { name: '全局搜索' })).toHaveAttribute(
        'aria-pressed',
        'true'
      );
      expect(screen.getByLabelText('全局搜索文件')).toBeInTheDocument();
      const submitBtn = screen.getByRole('button', { name: '搜索' });
      expect(submitBtn).toBeEnabled();
      expect(submitBtn).not.toHaveAttribute('aria-busy');
      fireEvent.submit(submitBtn.closest('form')!);
      expect(globalCtrl.handleGlobalSearch).toHaveBeenCalledTimes(1);

      const searchingCtrl = createMockController({
        searchMode: 'global',
        searchInput: 'Inception',
        searchingGlobal: true,
      });
      rerender(
        <FilePaneProvider ctrl={searchingCtrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      const loadingSubmitBtn = screen.getByRole('button', { name: '正在全局搜索' });
      expect(loadingSubmitBtn).toBeDisabled();
      expect(loadingSubmitBtn).toHaveAttribute('aria-busy', 'true');
      const spinner = loadingSubmitBtn.querySelector('svg');
      expect(spinner).not.toBeNull();
      expect(spinner).toHaveAttribute('aria-hidden', 'true');

      await user.click(screen.getByRole('button', { name: '当前筛选' }));
      expect(searchingCtrl.setSearchMode).toHaveBeenCalledWith('local');
      expect(searchingCtrl.setGlobalResults).toHaveBeenCalledWith(null);
    });

    it('renders global search results banner with reset button and error banner', async () => {
      const user = userEvent.setup();
      const ctrl = createMockController({
        globalResults: {
          query: 'Avatar',
          truncated: true,
          entries: [makeFmEntry({ id: '1', name: 'Avatar.mkv' })],
        },
        error: '目录读取失败',
      });

      render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      const statusBanner = screen.getByRole('status');
      expect(statusBanner).toHaveTextContent('全局搜索「Avatar」找到 1 项（仅展示前 200 项）');
      expect(screen.getByRole('alert')).toHaveTextContent('目录读取失败');

      await user.click(screen.getByRole('button', { name: '返回目录浏览' }));
      expect(ctrl.setGlobalResults).toHaveBeenCalledWith(null);
      expect(ctrl.setSearchInput).toHaveBeenCalledWith('');
      expect(ctrl.setSearchMode).toHaveBeenCalledWith('local');
    });

    it('invokes cancelGlobalSearch when switching to local mode, clearing search, or exiting global results', async () => {
      const user = userEvent.setup();
      const cancelGlobalSearch = vi.fn();
      const ctrl = createMockController({
        searchMode: 'global',
        searchInput: 'Matrix',
        searchingGlobal: true,
        globalResults: {
          query: 'Matrix',
          truncated: false,
          entries: [makeFmEntry({ id: 'm1', name: 'Matrix.mkv' })],
        },
        cancelGlobalSearch,
      });

      render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      await user.click(screen.getByRole('button', { name: '当前筛选' }));
      await user.click(screen.getByRole('button', { name: '清空搜索' }));
      await user.click(screen.getByRole('button', { name: '返回目录浏览' }));
      expect(cancelGlobalSearch).toHaveBeenCalledTimes(3);
    });

    it('announces local filter entry counts via pre-mounted LiveStatus without moving focus', async () => {
      vi.useFakeTimers();
      try {
        const initialCtrl = createMockController({
          listing: null,
          loading: false,
          entryCounts: { total: 0, folders: 0, files: 0 },
        });
        const { container, rerender } = render(
          <FilePaneProvider ctrl={initialCtrl}>
            <FilePaneToolbar />
          </FilePaneProvider>
        );

        const liveRegion = screen.getByRole('status');
        expect(liveRegion).toHaveAttribute('aria-live', 'polite');
        expect(liveRegion).toHaveAttribute('aria-atomic', 'true');
        expect(liveRegion).toHaveTextContent('');

        const loadingCtrl = createMockController({
          listing: null,
          loading: true,
          entryCounts: { total: 0, folders: 0, files: 0 },
        });
        rerender(
          <FilePaneProvider ctrl={loadingCtrl}>
            <FilePaneToolbar />
          </FilePaneProvider>
        );
        expect(liveRegion).toHaveTextContent('');

        const loadedCtrl = createMockController({
          loading: false,
          entryCounts: { total: 5, folders: 2, files: 3 },
        });
        rerender(
          <FilePaneProvider ctrl={loadedCtrl}>
            <FilePaneToolbar />
          </FilePaneProvider>
        );
        await act(async () => {
          await vi.advanceTimersByTimeAsync(300);
        });
        expect(liveRegion).toHaveTextContent('');

        const filterInput = screen.getByLabelText('过滤当前目录');
        filterInput.focus();

        const filteredCtrl = createMockController({
          loading: false,
          searchInput: 'Dune',
          entryCounts: { total: 2, folders: 0, files: 2 },
        });
        rerender(
          <FilePaneProvider ctrl={filteredCtrl}>
            <FilePaneToolbar />
          </FilePaneProvider>
        );
        await act(async () => {
          await vi.advanceTimersByTimeAsync(250);
        });
        expect(liveRegion).toHaveTextContent('当前筛选显示 2 项');
        expect(document.activeElement).toBe(filterInput);

        const emptyCtrl = createMockController({
          loading: false,
          searchInput: 'Nope',
          entryCounts: { total: 0, folders: 0, files: 0 },
        });
        rerender(
          <FilePaneProvider ctrl={emptyCtrl}>
            <FilePaneToolbar />
          </FilePaneProvider>
        );
        await act(async () => {
          await vi.advanceTimersByTimeAsync(250);
        });
        expect(liveRegion).toHaveTextContent('当前目录暂无匹配项');
        expect(document.activeElement).toBe(filterInput);

        vi.useRealTimers();
        const results = await axe.run(container, {
          rules: { 'color-contrast': { enabled: false } },
        });
        expect(results.violations).toEqual([]);
      } finally {
        vi.useRealTimers();
      }
    });
  });

  describe('toolbar action buttons', () => {
    it('triggers local actions (new folder, local organize, refresh Emby)', async () => {
      const user = userEvent.setup();
      const ctrl = createMockController({ isGdrive: false, readOnly: false });

      render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      await user.click(screen.getByRole('button', { name: /新建文件夹/ }));
      expect(ctrl.setMkdirName).toHaveBeenCalledWith('');
      expect(ctrl.setShowMkdir).toHaveBeenCalledWith(true);

      await user.click(screen.getByRole('button', { name: /目录整理/ }));
      expect(ctrl.setShowLocalOrganize).toHaveBeenCalledWith(true);

      await user.click(screen.getByRole('button', { name: /刷 Emby/ }));
      expect(ctrl.handleNotifyRefresh).toHaveBeenCalledWith(false, true);
    });

    it('triggers GDrive actions (compare STRM, refresh Rclone) and hides new folder when read-only', async () => {
      const user = userEvent.setup();
      const ctrl = createMockController({ isGdrive: true, readOnly: true });

      render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      expect(screen.queryByRole('button', { name: /新建文件夹/ })).not.toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: /对照 STRM/ }));
      expect(ctrl.setShowCompareStrm).toHaveBeenCalledWith(true);

      await user.click(screen.getByRole('button', { name: /刷 Rclone/ }));
      expect(ctrl.handleNotifyRefresh).toHaveBeenCalledWith(true, false);
    });

    it('disables listing-dependent and busy-sensitive action buttons appropriately', () => {
      const ctrl = createMockController({
        isGdrive: true,
        listing: null,
        busyAction: true,
      });

      render(
        <FilePaneProvider ctrl={ctrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );

      expect(screen.getByRole('button', { name: /对照 STRM/ })).toBeDisabled();
      expect(screen.getByRole('button', { name: /刷 Rclone/ })).toBeDisabled();
    });

    it('disables new folder button without listing and clears mkdirError when opening modal', async () => {
      const user = userEvent.setup();
      const setMkdirError = vi.fn();
      const noListingCtrl = createMockController({
        isGdrive: false,
        readOnly: false,
        listing: null,
        setMkdirError,
      });

      const { rerender } = render(
        <FilePaneProvider ctrl={noListingCtrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );
      expect(screen.getByRole('button', { name: /新建文件夹/ })).toBeDisabled();

      const readyCtrl = createMockController({
        isGdrive: false,
        readOnly: false,
        setMkdirError,
      });
      rerender(
        <FilePaneProvider ctrl={readyCtrl}>
          <FilePaneToolbar />
        </FilePaneProvider>
      );
      await user.click(screen.getByRole('button', { name: /新建文件夹/ }));
      expect(setMkdirError).toHaveBeenCalledWith('');
    });
  });
});
