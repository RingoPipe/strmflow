import { useRef } from 'react';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setAppDomainsStateForTest } from '../../../stores/appDomainsStore';
import {
  installFetchRouter,
  jsonResponse,
  makeConfig,
  makeDrive,
  makeOverview,
  makeTask,
} from '../../../test/fixtures';
import { DashboardPanel } from '../../DashboardPanel';
import { DASHBOARD_LAYOUT_STORAGE_KEY } from './layoutStorage';
import { resetDashboardLayoutCache } from './useDashboardLayout';
import { useFluidCanvasWidth } from './useFluidCanvasWidth';

function setupDashboardFixtures(options?: {
  serverLayout?: unknown;
  failSave?: boolean;
  onPutLayout?: (body: unknown) => void;
}) {
  let storedServerLayout = options?.serverLayout ?? null;
  installFetchRouter({
    'GET /api/dashboard/media': () => ({
      emby_connected: true,
      emby_summaries: [],
      latest_items: [],
      recent_added: [],
      recent_deleted: [],
      today_added_count: 1,
      today_deleted_count: 0,
    }),
    'GET /api/dashboard/layout': () => ({
      layout: storedServerLayout,
    }),
    'PUT /api/dashboard/layout': (req) => {
      if (options?.failSave) {
        return jsonResponse({ error: '服务端写入失败' }, 500);
      }
      options?.onPutLayout?.(req.body);
      storedServerLayout = req.body;
      return { layout: req.body };
    },
  });
  setAppDomainsStateForTest({
    config: makeConfig(),
    drives: [makeDrive()],
    tasks: [makeTask()],
    approvals: [],
  });
}

function WidthProbe({ fallback }: { fallback: number }) {
  const ref = useRef<HTMLDivElement>(null);
  const width = useFluidCanvasWidth(ref, fallback);
  return (
    <div ref={ref} data-testid="width-probe">
      {width}
    </div>
  );
}

describe('useFluidCanvasWidth', () => {
  const originalResizeObserver = globalThis.ResizeObserver;

  afterEach(() => {
    globalThis.ResizeObserver = originalResizeObserver;
  });

  it('tracks ResizeObserver updates and falls back to window resize when ResizeObserver is absent', () => {
    let observerCb: ResizeObserverCallback | null = null;
    class MockRO {
      constructor(cb: ResizeObserverCallback) {
        observerCb = cb;
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    }
    globalThis.ResizeObserver = MockRO as unknown as typeof ResizeObserver;

    const { unmount } = render(<WidthProbe fallback={1000} />);
    expect(screen.getByTestId('width-probe')).toHaveTextContent('1000');

    act(() => {
      observerCb?.([{ contentRect: { width: 840 } } as ResizeObserverEntry], {} as ResizeObserver);
    });
    expect(screen.getByTestId('width-probe')).toHaveTextContent('840');
    unmount();

    globalThis.ResizeObserver = undefined as unknown as typeof ResizeObserver;
    render(<WidthProbe fallback={960} />);
    const node = screen.getByTestId('width-probe');
    Object.defineProperty(node, 'clientWidth', { configurable: true, value: 640 });
    act(() => {
      window.dispatchEvent(new Event('resize'));
    });
    expect(node).toHaveTextContent('640');
  });
});

describe('DashboardPanel modular editor & widget warehouse', () => {
  beforeEach(() => {
    window.localStorage.clear();
    resetDashboardLayoutCache();
    setupDashboardFixtures();
  });

  it('edits widgets via warehouse add, variant/size switch, keyboard reorder, remove, and persists to server + localStorage', async () => {
    const putSpy = vi.fn();
    setupDashboardFixtures({ onPutLayout: putSpy });

    render(<DashboardPanel overview={makeOverview()} onNavigate={vi.fn()} />);

    fireEvent.click(screen.getByRole('button', { name: '自定义布局' }));

    const canvas = screen.getByTestId('dashboard-fluid-canvas');
    const warehouse = screen.getByRole('complementary', { name: '组件仓库' });
    expect(warehouse).toBeInTheDocument();

    fireEvent.click(within(warehouse).getByRole('button', { name: '添加组件 后台运行任务' }));
    expect(within(canvas).getByText('当前无运行中的后台任务')).toBeInTheDocument();

    const heroStyleGroup = within(canvas).getByRole('group', { name: '核心指标概览展示风格' });
    fireEvent.click(within(heroStyleGroup).getByRole('button', { name: '精密指标条' }));

    const heroSizeGroup = within(canvas).getByRole('group', { name: '核心指标概览弹性尺寸' });
    fireEvent.click(within(heroSizeGroup).getByRole('button', { name: '独占' }));

    fireEvent.click(within(canvas).getByRole('button', { name: '后移 核心指标概览' }));
    fireEvent.click(within(canvas).getByRole('button', { name: '移除组件 需要处理' }));

    const dock = screen.getByRole('region', { name: '仪表盘布局未保存操作' });
    expect(dock).toBeInTheDocument();
    fireEvent.click(within(dock).getByRole('button', { name: '保存布局' }));

    await waitFor(() => {
      expect(putSpy).toHaveBeenCalledTimes(1);
    });

    const stored = window.localStorage.getItem(DASHBOARD_LAYOUT_STORAGE_KEY);
    expect(stored).toBeTruthy();
    const parsed = JSON.parse(stored || '{}');
    expect(parsed.desktop.some((w: { type: string }) => w.type === 'active-jobs')).toBe(true);
    expect(parsed.desktop.some((w: { type: string }) => w.type === 'attention')).toBe(false);
    expect(parsed.desktop.find((w: { type: string }) => w.type === 'hero')?.variant).toBe('strip');
  });

  it('hydrates authoritative server layout over stale localStorage and keeps draft on save error', async () => {
    window.localStorage.setItem(
      DASHBOARD_LAYOUT_STORAGE_KEY,
      JSON.stringify({
        version: 1,
        desktop: [{ uid: 'stale-1', type: 'attention', size: 'S', variant: 'standard' }],
        mobile: [],
      })
    );
    setupDashboardFixtures({
      serverLayout: {
        version: 1,
        desktop: [{ uid: 'srv-1', type: 'pool-health', size: 'S', variant: 'summary' }],
        mobile: [{ uid: 'srv-m1', type: 'quick-actions', size: 'full', variant: 'grid' }],
      },
      failSave: true,
    });

    render(<DashboardPanel overview={makeOverview()} onNavigate={vi.fn()} />);

    const canvas = screen.getByTestId('dashboard-fluid-canvas');
    expect(
      await within(canvas).findByRole('heading', { name: '号池与凭据健康' })
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '自定义布局' }));
    fireEvent.click(screen.getByRole('button', { name: '清空画布' }));

    const dock = screen.getByRole('region', { name: '仪表盘布局未保存操作' });
    fireEvent.click(within(dock).getByRole('button', { name: '保存布局' }));

    await waitFor(() => {
      expect(screen.getByRole('complementary', { name: '组件仓库' })).toBeInTheDocument();
    });
    expect(within(canvas).getByText('当前画布暂无组件')).toBeInTheDocument();
  });

  it('reconciles stale localStorage when server layout is null, syncs on visibilitychange, and supports clean exit', async () => {
    window.localStorage.setItem(
      DASHBOARD_LAYOUT_STORAGE_KEY,
      JSON.stringify({
        version: 1,
        desktop: [{ uid: 'stale-only', type: 'pool-health', size: 'S', variant: 'summary' }],
        mobile: [],
      })
    );

    let serverLayout: unknown = null;
    installFetchRouter({
      'GET /api/dashboard/media': () => ({
        emby_connected: true,
        emby_summaries: [],
        latest_items: [],
        recent_added: [],
        recent_deleted: [],
        today_added_count: 1,
        today_deleted_count: 0,
      }),
      'GET /api/dashboard/layout': () => ({ layout: serverLayout }),
      'PUT /api/dashboard/layout': (req) => ({ layout: req.body }),
    });

    render(<DashboardPanel overview={makeOverview()} onNavigate={vi.fn()} />);

    const canvas = screen.getByTestId('dashboard-fluid-canvas');
    await waitFor(() => {
      expect(window.localStorage.getItem(DASHBOARD_LAYOUT_STORAGE_KEY)).toBeNull();
    });
    expect(within(canvas).getByRole('heading', { name: '最近新增与洗版' })).toBeInTheDocument();

    // Clean enter + exit ("完成编排") without PUT
    fireEvent.click(screen.getByRole('button', { name: '自定义布局' }));
    const profileGroup = screen.getByRole('group', { name: '选择正在编排的终端视图' });
    fireEvent.click(within(profileGroup).getByRole('button', { name: '手机端' }));
    fireEvent.click(within(profileGroup).getByRole('button', { name: '桌面端' }));
    fireEvent.click(screen.getByRole('button', { name: '完成编排' }));
    expect(screen.queryByRole('complementary', { name: '组件仓库' })).not.toBeInTheDocument();

    // Remote device updates server layout; returning to tab hydrates it automatically
    serverLayout = {
      version: 1,
      desktop: [{ uid: 'remote-1', type: 'quick-actions', size: 'M', variant: 'inline' }],
      mobile: [],
    };
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });

    expect(
      await within(canvas).findByRole('heading', { name: '快捷运维入口' })
    ).toBeInTheDocument();
  });

  it('supports profile switching, preset application, clearing canvas, sync to mobile, and discard', () => {
    render(<DashboardPanel overview={makeOverview()} onNavigate={vi.fn()} />);

    fireEvent.click(screen.getByRole('button', { name: '自定义布局' }));

    const canvas = screen.getByTestId('dashboard-fluid-canvas');
    const presetSelect = screen.getByLabelText('套用布局预设');
    fireEvent.change(presetSelect, { target: { value: 'minimal-monitor' } });
    expect(within(canvas).getByRole('heading', { name: '号池与凭据健康' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '同步到手机端' }));

    const profileGroup = screen.getByRole('group', { name: '选择正在编排的终端视图' });
    fireEvent.click(within(profileGroup).getByRole('button', { name: '手机端' }));
    expect(within(canvas).getByText('手机端画布预览 (390px)')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '清空画布' }));
    expect(within(canvas).getByText('当前画布暂无组件')).toBeInTheDocument();
    fireEvent.click(within(canvas).getByRole('button', { name: '恢复经典默认布局' }));
    expect(within(canvas).getByRole('heading', { name: '入库与变更动态' })).toBeInTheDocument();

    const dock = screen.getByRole('region', { name: '仪表盘布局未保存操作' });
    fireEvent.click(within(dock).getByRole('button', { name: '放弃修改' }));
    expect(screen.queryByRole('complementary', { name: '组件仓库' })).not.toBeInTheDocument();
  });

  it('supports JSON export/import modal validation and import application', () => {
    render(<DashboardPanel overview={makeOverview()} onNavigate={vi.fn()} />);

    fireEvent.click(screen.getByRole('button', { name: '自定义布局' }));
    fireEvent.click(screen.getByRole('button', { name: '导入/导出' }));

    const textarea = screen.getByLabelText('布局配置 JSON') as HTMLTextAreaElement;
    expect(textarea.value).toContain('"desktop"');

    fireEvent.change(textarea, { target: { value: '{broken' } });
    fireEvent.click(screen.getByRole('button', { name: '应用导入配置' }));
    expect(screen.getByText(/JSON 格式无效/)).toBeInTheDocument();

    fireEvent.change(textarea, {
      target: {
        value: JSON.stringify({
          version: 1,
          desktop: [{ uid: 'imp-1', type: 'quick-actions', size: 'M', variant: 'inline' }],
          mobile: [{ uid: 'imp-m1', type: 'quick-actions', size: 'full', variant: 'grid' }],
        }),
      },
    });
    fireEvent.click(screen.getByRole('button', { name: '应用导入配置' }));

    const canvas = screen.getByTestId('dashboard-fluid-canvas');
    expect(within(canvas).getByRole('heading', { name: '快捷运维入口' })).toBeInTheDocument();
  });

  it('supports pointer drag insert, reorder, cancel on Escape, and drag-back-to-warehouse removal', () => {
    render(<DashboardPanel overview={makeOverview()} onNavigate={vi.fn()} />);

    fireEvent.click(screen.getByRole('button', { name: '自定义布局' }));

    const canvas = screen.getByTestId('dashboard-fluid-canvas');
    const warehouse = screen.getByRole('complementary', { name: '组件仓库' });
    vi.spyOn(warehouse, 'getBoundingClientRect').mockReturnValue({
      left: 800,
      right: 1100,
      top: 0,
      bottom: 800,
      width: 300,
      height: 800,
      x: 800,
      y: 0,
      toJSON: () => ({}),
    });

    const addBtn = within(warehouse).getByRole('button', { name: '添加组件 快捷运维入口' });
    const cardEl = addBtn.closest('div.cursor-grab');
    expect(cardEl).not.toBeNull();

    const dispatchPointer = (
      target: EventTarget,
      type: 'pointerdown' | 'pointermove' | 'pointerup' | 'pointercancel',
      init: { button?: number; clientX?: number; clientY?: number } = {}
    ) => {
      const evt = new MouseEvent(type, {
        bubbles: true,
        cancelable: true,
        button: init.button ?? 0,
        clientX: init.clientX ?? 0,
        clientY: init.clientY ?? 0,
      });
      act(() => {
        target.dispatchEvent(evt);
      });
    };

    // Non-primary button should be ignored
    dispatchPointer(cardEl!, 'pointerdown', { button: 2, clientX: 850, clientY: 120 });

    // Warehouse drag cancelled by Escape
    dispatchPointer(cardEl!, 'pointerdown', { button: 0, clientX: 850, clientY: 120 });
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(within(canvas).queryByRole('heading', { name: '快捷运维入口' })).not.toBeInTheDocument();

    // Warehouse drag onto canvas inserts widget
    dispatchPointer(cardEl!, 'pointerdown', { button: 0, clientX: 850, clientY: 120 });
    dispatchPointer(window, 'pointermove', { clientX: 200, clientY: 100 });
    dispatchPointer(window, 'pointerup', { clientX: 200, clientY: 100 });
    expect(within(canvas).getByRole('heading', { name: '快捷运维入口' })).toBeInTheDocument();

    // Canvas drag reorder within canvas
    const dragHandle = within(canvas).getByRole('button', { name: '拖拽排序 快捷运维入口' });
    dispatchPointer(dragHandle, 'pointerdown', { button: 0, clientX: 200, clientY: 100 });
    dispatchPointer(window, 'pointermove', { clientX: 10, clientY: 10 });
    dispatchPointer(window, 'pointerup', { clientX: 10, clientY: 10 });
    expect(within(canvas).getByRole('heading', { name: '快捷运维入口' })).toBeInTheDocument();

    // Canvas drag cancelled by pointercancel
    const currentDragHandle = within(canvas).getByRole('button', {
      name: '拖拽排序 快捷运维入口',
    });
    dispatchPointer(currentDragHandle, 'pointerdown', { button: 0, clientX: 200, clientY: 100 });
    dispatchPointer(window, 'pointercancel');

    // Canvas drag onto warehouse removes widget
    const removeDragHandle = within(canvas).getByRole('button', {
      name: '拖拽排序 快捷运维入口',
    });
    dispatchPointer(removeDragHandle, 'pointerdown', { button: 0, clientX: 200, clientY: 100 });
    dispatchPointer(window, 'pointermove', { clientX: 900, clientY: 200 });
    dispatchPointer(window, 'pointerup', { clientX: 900, clientY: 200 });
    expect(
      within(canvas).queryByRole('button', { name: '拖拽排序 快捷运维入口' })
    ).not.toBeInTheDocument();
  });
});
