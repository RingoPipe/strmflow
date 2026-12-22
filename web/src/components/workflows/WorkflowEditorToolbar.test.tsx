import { fireEvent, render, renderHook, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeConfig, makeWorkflow } from '../../test/fixtures';
import { WorkflowEditorToolbar } from './WorkflowEditorToolbar';
import { WorkflowStudioProvider } from './WorkflowStudioProvider';
import { useWorkflowStudioContext, type WorkflowStudioContextValue } from './workflowStudioContext';

function renderToolbar(overrides: Partial<WorkflowStudioContextValue> = {}) {
  const props: WorkflowStudioContextValue = {
    draft: makeWorkflow({ name: 'Nightly Pipeline', enabled: true }),
    dirty: false,
    saving: false,
    running: false,
    canUndo: true,
    canRedo: true,
    leftCollapsed: false,
    rightCollapsed: false,
    onNameChange: vi.fn(),
    onEnabledChange: vi.fn(),
    onUndo: vi.fn(),
    onRedo: vi.fn(),
    onAddNode: vi.fn(),
    onSave: vi.fn(),
    onRun: vi.fn(),
    onDeleteWorkflow: vi.fn(),
    selectedNode: null,
    rightMode: 'inspector',
    runs: [],
    loadingRuns: false,
    activeRun: null,
    config: makeConfig(),
    drives: [],
    tasks: [],
    webhookUrl: '',
    visibleWebhookToken: '',
    rotatingToken: false,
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
    ...overrides,
  };
  return {
    ...render(
      <WorkflowStudioProvider value={props}>
        <WorkflowEditorToolbar />
      </WorkflowStudioProvider>
    ),
    props,
  };
}

describe('WorkflowEditorToolbar', () => {
  it('renders controls, wires callbacks, and passes axe accessibility audit', async () => {
    const user = userEvent.setup();
    const { container, props } = renderToolbar({ dirty: true });

    const nameInput = screen.getByLabelText('工作流名称');
    expect(nameInput).toHaveValue('Nightly Pipeline');
    fireEvent.change(nameInput, { target: { value: 'Updated Pipeline' } });
    expect(props.onNameChange).toHaveBeenCalledWith('Updated Pipeline');

    // Switch label reflects enabled state
    const enableSwitch = screen.getByRole('switch', { name: '已启用' });
    await user.click(enableSwitch);
    expect(props.onEnabledChange).toHaveBeenCalledWith(false);

    // Dirty badge visible
    expect(screen.getByText('未保存')).toBeInTheDocument();

    // History buttons inside group
    expect(screen.getByRole('group', { name: '历史记录' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '撤销' }));
    expect(props.onUndo).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: '重做' }));
    expect(props.onRedo).toHaveBeenCalledTimes(1);

    // Save, Run, Delete
    await user.click(screen.getByRole('button', { name: /保存/ }));
    expect(props.onSave).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: /立即运行/ }));
    expect(props.onRun).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: '删除此工作流' }));
    expect(props.onDeleteWorkflow).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('reflects disabled states for undo/redo/saving/running and hides dirty badge when clean', () => {
    renderToolbar({
      draft: makeWorkflow({ enabled: false }),
      dirty: false,
      saving: true,
      running: true,
      canUndo: false,
      canRedo: false,
    });

    expect(screen.getByRole('switch', { name: '已停用' })).toBeInTheDocument();
    expect(screen.queryByText('未保存')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '撤销' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '重做' })).toBeDisabled();
    expect(screen.getByRole('button', { name: /保存中/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: /运行中/ })).toBeDisabled();
  });

  it('throws when useWorkflowStudioContext is called outside WorkflowStudioProvider', () => {
    const errSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      expect(() => renderHook(() => useWorkflowStudioContext())).toThrow(
        'useWorkflowStudioContext must be used within WorkflowStudioProvider'
      );
    } finally {
      errSpy.mockRestore();
    }
  });
});
