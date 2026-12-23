import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { getToasts } from '../../stores/toastStore';
import { makeConfig, makeDrive, makeTask, makeWorkflow } from '../../test/fixtures';
import * as clipboard from '../../utils/clipboard';
import { useWorkflowStudioActions } from './useWorkflowStudioActions';
import { useWorkflowStudioContextValue } from './useWorkflowStudioContextValue';
import { useWorkflowStudioUiState } from './useWorkflowStudioUiState';

describe('useWorkflowStudioUiState', () => {
  it('manages selection, templates visibility, right mode, and sidebar collapse state', () => {
    const { result } = renderHook(() => useWorkflowStudioUiState());

    expect(result.current.selectedNodeId).toBeNull();
    expect(result.current.selectedEdgeId).toBeNull();
    expect(result.current.showTemplates).toBe(false);
    expect(result.current.rightMode).toBe('inspector');
    expect(result.current.leftCollapsed).toBe(false);
    expect(result.current.rightCollapsed).toBe(false);

    act(() => {
      result.current.handleToggleTemplates();
      result.current.handleToggleLeft();
      result.current.handleToggleRight();
      result.current.handleShowRuns();
    });

    expect(result.current.showTemplates).toBe(true);
    expect(result.current.leftCollapsed).toBe(true);
    expect(result.current.rightCollapsed).toBe(true);
    expect(result.current.rightMode).toBe('runs');

    act(() => {
      result.current.handleSelectNode('node-1');
    });
    expect(result.current.selectedNodeId).toBe('node-1');
    expect(result.current.rightMode).toBe('runs');

    act(() => {
      result.current.handleSelectNodeFromCanvas(null);
    });
    expect(result.current.selectedNodeId).toBeNull();
    expect(result.current.rightMode).toBe('runs');

    act(() => {
      result.current.handleSelectNodeFromCanvas('node-2');
      result.current.setSelectedEdgeId('edge-1');
      result.current.handleWorkflowCreated();
    });
    expect(result.current.selectedNodeId).toBe('node-2');
    expect(result.current.selectedEdgeId).toBe('edge-1');
    expect(result.current.rightMode).toBe('inspector');
    expect(result.current.showTemplates).toBe(false);

    act(() => {
      result.current.handleResetSelection();
    });
    expect(result.current.selectedNodeId).toBeNull();
    expect(result.current.selectedEdgeId).toBeNull();
  });
});

describe('useWorkflowStudioActions', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  it('derives webhook URL from revealed token fallback and handles null draft/config safely', () => {
    const commitHistory = vi.fn();
    const loadRuns = vi.fn().mockResolvedValue(undefined);
    const config = makeConfig({
      server: { ...makeConfig().server, public_url: 'https://sf.example' },
    });
    const draft = makeWorkflow({ id: 'wf-9', webhook_token: 'stored-token' });

    const { result, rerender } = renderHook(
      (props: {
        draft: typeof draft | null;
        config: typeof config | null;
        revealedTokens: Record<string, string>;
      }) =>
        useWorkflowStudioActions({
          draft: props.draft,
          config: props.config,
          revealedTokens: props.revealedTokens,
          commitHistory,
          loadRuns,
        }),
      {
        initialProps: {
          draft: null as typeof draft | null,
          config: null as typeof config | null,
          revealedTokens: {} as Record<string, string>,
        },
      }
    );

    expect(result.current.visibleWebhookToken).toBe('');
    expect(result.current.webhookUrl).toBe('');

    act(() => {
      result.current.handleRefreshRuns();
    });
    expect(loadRuns).not.toHaveBeenCalled();

    rerender({ draft, config, revealedTokens: {} });
    expect(result.current.visibleWebhookToken).toBe('stored-token');
    expect(result.current.webhookUrl).toBe(
      'https://sf.example/api/workflows/wf-9/trigger?token=stored-token'
    );

    rerender({ draft, config, revealedTokens: { 'wf-9': 'fresh-token' } });
    expect(result.current.visibleWebhookToken).toBe('fresh-token');
    expect(result.current.webhookUrl).toBe(
      'https://sf.example/api/workflows/wf-9/trigger?token=fresh-token'
    );

    act(() => {
      result.current.handleRefreshRuns();
    });
    expect(loadRuns).toHaveBeenCalledWith('wf-9');
  });

  it('commits workflow metadata changes with expected coalesce keys', () => {
    const draft = makeWorkflow({ id: 'wf-1', name: 'Old', description: 'Desc', enabled: true });
    const commitHistory = vi.fn();
    const loadRuns = vi.fn().mockResolvedValue(undefined);

    const { result } = renderHook(() =>
      useWorkflowStudioActions({
        draft,
        config: makeConfig(),
        revealedTokens: {},
        commitHistory,
        loadRuns,
      })
    );

    act(() => {
      result.current.handleNameChange('New Name');
      result.current.handleEnabledChange(false);
      result.current.handleDescriptionChange('New Desc');
    });

    expect(commitHistory).toHaveBeenCalledTimes(3);
    const [nameUpdater, nameOpts] = commitHistory.mock.calls[0];
    expect(nameUpdater(draft).name).toBe('New Name');
    expect(nameOpts).toEqual({ coalesceKey: 'workflow:name' });

    const [enabledUpdater, enabledOpts] = commitHistory.mock.calls[1];
    expect(enabledUpdater(draft).enabled).toBe(false);
    expect(enabledOpts).toBeUndefined();

    const [descUpdater, descOpts] = commitHistory.mock.calls[2];
    expect(descUpdater(draft).description).toBe('New Desc');
    expect(descOpts).toEqual({ coalesceKey: 'workflow:description' });
  });

  it('shows success and error toasts for webhook clipboard copies', async () => {
    const draft = makeWorkflow({ id: 'wf-copy', webhook_token: 'tok' });
    const copySpy = vi.spyOn(clipboard, 'copyToClipboard');

    const { result } = renderHook(() =>
      useWorkflowStudioActions({
        draft,
        config: makeConfig(),
        revealedTokens: {},
        commitHistory: vi.fn(),
        loadRuns: vi.fn().mockResolvedValue(undefined),
      })
    );

    copySpy.mockResolvedValueOnce(true);
    act(() => {
      result.current.handleCopyWebhook('已复制地址');
    });
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '已复制地址' })
      );
    });

    copySpy.mockResolvedValueOnce(false);
    act(() => {
      result.current.handleCopyWebhook('已复制地址');
    });
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '复制 Webhook 地址失败，请手动复制' })
      );
    });
  });
});

describe('useWorkflowStudioContextValue', () => {
  it('returns null until both draft and config are available, then assembles context value', () => {
    const draft = makeWorkflow({ id: 'wf-ctx' });
    const config = makeConfig();
    const baseOptions = {
      draft: null as typeof draft | null,
      config: null as typeof config | null,
      dirty: false,
      saving: false,
      running: false,
      canUndo: true,
      canRedo: false,
      leftCollapsed: false,
      rightCollapsed: true,
      selectedNode: null,
      rightMode: 'inspector' as const,
      runs: [],
      loadingRuns: false,
      activeRun: null,
      drives: [makeDrive()],
      tasks: [makeTask()],
      webhookUrl: 'https://example.com/hook',
      visibleWebhookToken: 'tok',
      rotatingToken: false,
      onToggleLeft: vi.fn(),
      onToggleRight: vi.fn(),
      onNameChange: vi.fn(),
      onEnabledChange: vi.fn(),
      onUndo: vi.fn(),
      onRedo: vi.fn(),
      onAddNode: vi.fn(),
      onSave: vi.fn(),
      onRun: vi.fn(),
      onDeleteWorkflow: vi.fn(),
      onSetRightMode: vi.fn(),
      onRefreshRuns: vi.fn(),
      onSelectRun: vi.fn(),
      onSelectNode: vi.fn(),
      onDescriptionChange: vi.fn(),
      onCopyWebhook: vi.fn(),
      onRotateWebhookToken: vi.fn(),
      onUpdateSelectedNode: vi.fn(),
      onUpdateSelectedNodeConfig: vi.fn(),
      onConnectNodes: vi.fn(),
      onDeleteNode: vi.fn(),
      onDeleteEdge: vi.fn(),
    };

    const { result, rerender } = renderHook(
      (props: typeof baseOptions) => useWorkflowStudioContextValue(props),
      { initialProps: baseOptions }
    );
    expect(result.current).toBeNull();

    rerender({ ...baseOptions, draft, config: null });
    expect(result.current).toBeNull();

    rerender({ ...baseOptions, draft, config });
    expect(result.current).not.toBeNull();
    expect(result.current?.draft).toBe(draft);
    expect(result.current?.config).toBe(config);
    expect(result.current?.rightCollapsed).toBe(true);
    expect(result.current?.webhookUrl).toBe('https://example.com/hook');
  });
});
