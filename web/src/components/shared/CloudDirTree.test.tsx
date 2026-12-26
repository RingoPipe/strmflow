import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { CloudDirTree, CloudTreeBreadcrumbs, type CloudDirTreeNode } from './CloudDirTree';

const BREADCRUMBS = [
  { id: 'drv-1', name: 'Media Drive' },
  { id: 'dir-movies', name: 'Movies' },
];

const DIRS: CloudDirTreeNode[] = [
  { id: 'dir-4k', name: '4K Remux', is_dir: true },
  { id: 'dir-anime', name: 'Anime', is_dir: true },
];

describe('CloudTreeBreadcrumbs and CloudDirTree', () => {
  it('renders breadcrumbs inside a labeled nav landmark with aria-current and invokes onNavigate', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();

    const { container } = render(
      <CloudTreeBreadcrumbs breadcrumbs={BREADCRUMBS} onNavigate={onNavigate} />
    );

    const nav = screen.getByRole('navigation', { name: '目录路径' });
    const list = within(nav).getByRole('list');
    expect(list.tagName).toBe('OL');
    const items = within(list).getAllByRole('listitem');
    expect(items).toHaveLength(2);
    expect(items[0].querySelector('svg')).toBeNull();
    expect(items[1].querySelector('svg')).toHaveAttribute('aria-hidden', 'true');

    const rootBtn = within(nav).getByRole('button', { name: 'Media Drive' });
    const activeBtn = within(nav).getByRole('button', { name: 'Movies' });
    expect(rootBtn).not.toHaveAttribute('aria-current');
    expect(activeBtn).toHaveAttribute('aria-current', 'location');
    expect(rootBtn).toHaveClass('inline-flex', 'items-center', 'min-h-6', 'min-w-6', 'px-1');
    expect(activeBtn).toHaveClass('inline-flex', 'items-center', 'min-h-6', 'min-w-6', 'px-1');

    await user.click(rootBtn);
    expect(onNavigate).toHaveBeenCalledWith(BREADCRUMBS[0]);

    await user.click(activeBtn);
    expect(onNavigate).toHaveBeenCalledWith(BREADCRUMBS[1]);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders list variant with selection checkboxes, enter actions, loading/empty states, and passes axe', async () => {
    const user = userEvent.setup();
    const onNavigateBreadcrumb = vi.fn();
    const onToggleSelect = vi.fn();
    const onEnterDir = vi.fn();

    const { container, rerender } = render(
      <CloudDirTree
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={onNavigateBreadcrumb}
        items={DIRS}
        isItemSelected={(item) => item.id === 'dir-4k'}
        onToggleSelect={onToggleSelect}
        onEnterDir={onEnterDir}
        enterLabel="打开目录"
      />
    );

    const dirTree = screen.getByRole('tree', { name: '云端目录列表' });
    expect(dirTree).toHaveAttribute('aria-multiselectable', 'true');
    const treeItems = within(dirTree).getAllByRole('treeitem');
    expect(treeItems).toHaveLength(2);
    expect(treeItems[0]).toHaveAttribute('aria-expanded', 'false');
    expect(treeItems[0]).toHaveAttribute('aria-selected', 'true');
    expect(treeItems[0]).toHaveAttribute('tabindex', '0');
    expect(treeItems[1]).toHaveAttribute('aria-expanded', 'false');
    expect(treeItems[1]).toHaveAttribute('aria-selected', 'false');
    expect(treeItems[1]).toHaveAttribute('tabindex', '-1');

    const checkboxes = screen.getAllByRole('checkbox');
    expect(checkboxes).toHaveLength(2);
    expect(checkboxes[0]).toBeChecked();
    expect(checkboxes[1]).not.toBeChecked();

    await user.click(checkboxes[1]);
    expect(onToggleSelect).toHaveBeenCalledWith(DIRS[1]);

    const enterFirst = screen.getByRole('button', { name: '打开目录 4K Remux' });
    const enterSecond = screen.getByRole('button', { name: '打开目录 Anime' });
    expect(enterFirst.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
    expect(enterSecond.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
    const decorativeIcons = container.querySelectorAll('svg');
    expect(decorativeIcons.length).toBeGreaterThan(0);
    decorativeIcons.forEach((svg) => {
      expect(svg).toHaveAttribute('aria-hidden', 'true');
    });

    await user.click(enterFirst);
    expect(onEnterDir).toHaveBeenCalledWith(DIRS[0]);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    // Without onToggleSelect, checkboxes are omitted
    rerender(
      <CloudDirTree
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={onNavigateBreadcrumb}
        items={DIRS}
        onEnterDir={onEnterDir}
        hideBreadcrumbs
      />
    );
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Media Drive' })).not.toBeInTheDocument();

    // Loading state
    rerender(
      <CloudDirTree
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={onNavigateBreadcrumb}
        items={[]}
        loading
        loadingText="正在读取目录..."
        onEnterDir={onEnterDir}
      />
    );
    expect(screen.getByRole('status')).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByText('正在读取目录...')).toHaveClass('sr-only');
    expect(container.querySelectorAll('.skeleton-shimmer').length).toBeGreaterThan(0);

    // Empty state
    rerender(
      <CloudDirTree
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={onNavigateBreadcrumb}
        items={[]}
        emptyText="此目录为空"
        onEnterDir={onEnterDir}
      />
    );
    expect(screen.getByText('此目录为空')).toBeInTheDocument();
  });

  it('renders table variant with rows, loading colSpan, and empty colSpan', async () => {
    const user = userEvent.setup();
    const onNavigateBreadcrumb = vi.fn();

    const { rerender } = render(
      <CloudDirTree
        variant="table"
        colSpan={2}
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={onNavigateBreadcrumb}
        items={DIRS}
        tableHead={
          <tr>
            <th>名称</th>
            <th>ID</th>
          </tr>
        }
        renderRow={(item) => (
          <tr key={item.id}>
            <td>{item.name}</td>
            <td>{item.id}</td>
          </tr>
        )}
      />
    );

    expect(screen.getByText('4K Remux')).toBeInTheDocument();
    expect(screen.getByText('dir-anime')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Media Drive' }));
    expect(onNavigateBreadcrumb).toHaveBeenCalledWith(BREADCRUMBS[0]);

    rerender(
      <CloudDirTree<CloudDirTreeNode>
        variant="table"
        colSpan={2}
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={onNavigateBreadcrumb}
        items={[]}
        loading
        tableHead={
          <tr>
            <th>名称</th>
            <th>ID</th>
          </tr>
        }
        renderRow={(item) => <tr key={item.id} />}
      />
    );
    const loadingCell = screen.getByText('加载中...');
    expect(loadingCell).toHaveAttribute('colspan', '2');
    expect(loadingCell).toHaveAttribute('role', 'status');
    expect(loadingCell).toHaveAttribute('aria-busy', 'true');

    rerender(
      <CloudDirTree<CloudDirTreeNode>
        variant="table"
        colSpan={2}
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={onNavigateBreadcrumb}
        items={[]}
        tableHead={
          <tr>
            <th>名称</th>
            <th>ID</th>
          </tr>
        }
        renderRow={(item) => <tr key={item.id} />}
      />
    );
    const emptyCell = screen.getByText('当前目录无子文件夹');
    expect(emptyCell).toHaveAttribute('colspan', '2');
  });

  it('reveals long CJK directory names via PathDisplay without toggling selection checkbox', async () => {
    const user = userEvent.setup();
    const onToggleSelect = vi.fn();
    const longDirName = '[Sakurato] 葬送的芙莉莲 Sousou no Frieren [BDrip 1080p HEVC-10bit 收藏版]';

    render(
      <CloudDirTree
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={vi.fn()}
        items={[{ id: 'dir-cjk', name: longDirName, is_dir: true }]}
        isItemSelected={() => false}
        onToggleSelect={onToggleSelect}
        onEnterDir={vi.fn()}
      />
    );

    const nameBtn = screen.getByRole('button', { name: longDirName });
    await user.click(nameBtn);
    expect(await screen.findByRole('tooltip')).toHaveTextContent(longDirName);
    expect(onToggleSelect).not.toHaveBeenCalled();

    await user.click(screen.getByRole('checkbox', { name: `选择 ${longDirName}` }));
    expect(onToggleSelect).toHaveBeenCalledTimes(1);
  });

  it('supports list view defaults without isItemSelected, loading with stale items, custom classNames, and keyboard activation', async () => {
    const user = userEvent.setup();
    const onToggleSelect = vi.fn();
    const onEnterDir = vi.fn();

    const { container, rerender } = render(
      <CloudDirTree
        breadcrumbs={[]}
        onNavigateBreadcrumb={vi.fn()}
        items={DIRS}
        onToggleSelect={onToggleSelect}
        onEnterDir={onEnterDir}
        listClassName="custom-list-box"
        breadcrumbClassName="custom-crumb-bar"
      />
    );

    expect(container.querySelector('.custom-list-box')).toBeInTheDocument();
    const firstCheckbox = screen.getByRole('checkbox', { name: '选择 4K Remux' });
    expect(firstCheckbox).not.toBeChecked();

    firstCheckbox.focus();
    await user.keyboard(' ');
    expect(onToggleSelect).toHaveBeenCalledWith(DIRS[0]);

    const enterBtn = screen.getByRole('button', { name: '进入下级 4K Remux' });
    enterBtn.focus();
    await user.keyboard('{Enter}');
    expect(onEnterDir).toHaveBeenCalledWith(DIRS[0]);

    // Loading takes precedence over stale items
    rerender(
      <CloudDirTree
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={vi.fn()}
        items={DIRS}
        loading
        onToggleSelect={onToggleSelect}
        onEnterDir={onEnterDir}
      />
    );
    expect(screen.getByRole('status')).toHaveAttribute('aria-busy', 'true');
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
  });

  it('supports table variant hideBreadcrumbs, custom labels, loading over stale items, and passes axe', async () => {
    const onNavigateBreadcrumb = vi.fn();
    const tableHead = (
      <tr>
        <th scope="col">名称</th>
        <th scope="col">ID</th>
      </tr>
    );
    const renderRow = (item: CloudDirTreeNode) => (
      <tr key={item.id}>
        <td>{item.name}</td>
        <td>{item.id}</td>
      </tr>
    );

    const { container, rerender } = render(
      <CloudDirTree
        variant="table"
        colSpan={2}
        tableLabel="自定义云端表"
        scrollContainerClassName="custom-scroll-box"
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={onNavigateBreadcrumb}
        items={DIRS}
        tableHead={tableHead}
        renderRow={renderRow}
      />
    );

    expect(container.querySelector('.custom-scroll-box')).toBeInTheDocument();
    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    rerender(
      <CloudDirTree
        variant="table"
        colSpan={2}
        hideBreadcrumbs
        loading
        loadingText="正在加载表格..."
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={onNavigateBreadcrumb}
        items={DIRS}
        tableHead={tableHead}
        renderRow={renderRow}
      />
    );
    expect(screen.queryByRole('navigation', { name: '目录路径' })).not.toBeInTheDocument();
    expect(screen.getByText('正在加载表格...')).toHaveAttribute('colspan', '2');
    expect(screen.queryByText('4K Remux')).not.toBeInTheDocument();

    rerender(
      <CloudDirTree
        variant="table"
        colSpan={2}
        hideBreadcrumbs
        emptyText="表格无数据"
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={onNavigateBreadcrumb}
        items={[]}
        tableHead={tableHead}
        renderRow={renderRow}
      />
    );
    expect(screen.getByText('表格无数据')).toHaveAttribute('colspan', '2');
  });

  it('supports keyboard tree navigation (ArrowDown/Up/Home/End/Right/Left/Enter/Space) and clamps roving tabindex', async () => {
    const user = userEvent.setup();
    const onNavigateBreadcrumb = vi.fn();
    const onToggleSelect = vi.fn();
    const onEnterDir = vi.fn();

    const items: CloudDirTreeNode[] = [
      { id: 'dir-1', name: 'Alpha', is_dir: true },
      { id: 'dir-2', name: 'Beta', is_dir: true },
      { id: 'file-3', name: 'Notes.txt', is_dir: false },
    ];

    const { rerender } = render(
      <CloudDirTree
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={onNavigateBreadcrumb}
        items={items}
        isItemSelected={(item) => item.id === 'dir-2'}
        onToggleSelect={onToggleSelect}
        onEnterDir={onEnterDir}
      />
    );

    const treeItems = screen.getAllByRole('treeitem');
    expect(treeItems[0]).toHaveAttribute('tabindex', '0');
    expect(treeItems[2]).not.toHaveAttribute('aria-expanded');

    act(() => {
      treeItems[0].focus();
    });
    await user.keyboard('{ArrowDown}');
    expect(treeItems[1]).toHaveFocus();
    expect(treeItems[1]).toHaveAttribute('tabindex', '0');

    await user.keyboard(' ');
    expect(onToggleSelect).toHaveBeenCalledWith(items[1]);

    await user.keyboard('{ArrowRight}');
    expect(onEnterDir).toHaveBeenCalledWith(items[1]);

    await user.keyboard('{Enter}');
    expect(onEnterDir).toHaveBeenCalledTimes(2);

    await user.keyboard('{ArrowLeft}');
    expect(onNavigateBreadcrumb).toHaveBeenCalledWith(BREADCRUMBS[0]);

    await user.keyboard('{End}');
    expect(treeItems[2]).toHaveFocus();
    // Entering a non-directory node via ArrowRight/Enter is a no-op
    await user.keyboard('{ArrowRight}{Enter}');
    expect(onEnterDir).toHaveBeenCalledTimes(2);

    await user.keyboard('{Home}');
    expect(treeItems[0]).toHaveFocus();

    await user.keyboard('{ArrowUp}');
    expect(treeItems[0]).toHaveFocus();

    // Move focus to last item, then shrink items -> roving tabindex clamps to remaining last item
    await user.keyboard('{End}');
    expect(treeItems[2]).toHaveFocus();
    rerender(
      <CloudDirTree
        breadcrumbs={[{ id: 'drv-1', name: 'Media Drive' }]}
        onNavigateBreadcrumb={onNavigateBreadcrumb}
        items={[items[0]]}
        onToggleSelect={onToggleSelect}
        onEnterDir={onEnterDir}
      />
    );
    const remaining = screen.getByRole('treeitem');
    expect(remaining).toHaveAttribute('tabindex', '0');
    act(() => {
      remaining.focus();
    });
    // ArrowLeft at root breadcrumb (length 1) is a safe no-op
    await user.keyboard('{ArrowLeft}');
    expect(onNavigateBreadcrumb).toHaveBeenCalledTimes(1);
  });

  it('renders accessible error and retry states in both list and table variants without axe violations', async () => {
    const user = userEvent.setup();
    const onRetry = vi.fn();

    const { container, rerender } = render(
      <CloudDirTree
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={vi.fn()}
        items={[]}
        error="加载云端目录失败"
        onRetry={onRetry}
        retryLabel="重新加载"
        onEnterDir={vi.fn()}
      />
    );

    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('加载云端目录失败');
    await user.click(screen.getByRole('button', { name: '重新加载' }));
    expect(onRetry).toHaveBeenCalledTimes(1);

    const listResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(listResults.violations).toEqual([]);

    rerender(
      <CloudDirTree<CloudDirTreeNode>
        variant="table"
        colSpan={2}
        breadcrumbs={BREADCRUMBS}
        onNavigateBreadcrumb={vi.fn()}
        items={[]}
        error="网盘连接超时"
        onRetry={onRetry}
        tableHead={
          <tr>
            <th scope="col">名称</th>
            <th scope="col">ID</th>
          </tr>
        }
        renderRow={(item) => <tr key={item.id} />}
      />
    );

    expect(screen.getByRole('alert')).toHaveTextContent('网盘连接超时');
    await user.click(screen.getByRole('button', { name: '重试' }));
    expect(onRetry).toHaveBeenCalledTimes(2);

    const tableResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(tableResults.violations).toEqual([]);
  });
});
