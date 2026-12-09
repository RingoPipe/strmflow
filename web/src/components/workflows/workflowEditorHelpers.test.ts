import { describe, expect, it } from 'vitest';
import { makeDrive, makeTask, makeWorkflow } from '../../test/fixtures';
import {
  appendNodeToDraft,
  buildBlankWorkflowPayload,
  buildWebhookTriggerUrl,
  connectNodesInDraft,
  createNodeForDraft,
  isEditableElement,
} from './workflowEditorHelpers';

describe('workflowEditorHelpers', () => {
  it('identifies editable DOM elements accurately', () => {
    const input = document.createElement('input');
    const textarea = document.createElement('textarea');
    const select = document.createElement('select');
    const button = document.createElement('button');
    const editableDiv = document.createElement('div');
    Object.defineProperty(editableDiv, 'isContentEditable', { value: true });

    expect(isEditableElement(input)).toBe(true);
    expect(isEditableElement(textarea)).toBe(true);
    expect(isEditableElement(select)).toBe(true);
    expect(isEditableElement(editableDiv)).toBe(true);
    expect(isEditableElement(button)).toBe(false);
    expect(isEditableElement(null)).toBe(false);
  });

  it('builds blank workflow payload with sequential numbering and a manual trigger node', () => {
    const payload = buildBlankWorkflowPayload(2);
    expect(payload.name).toBe('新工作流 3');
    expect(payload.enabled).toBe(true);
    expect(payload.edges).toEqual([]);
    expect(payload.nodes).toHaveLength(1);
    expect(payload.nodes?.[0].kind).toBe('trigger_manual');
  });

  it('creates nodes positioned to the right of existing nodes and fills default drive/task IDs', () => {
    const draft = makeWorkflow({
      nodes: [
        {
          id: 'n1',
          kind: 'trigger_manual',
          label: '手动触发',
          x: 100,
          y: 120,
          config: {},
          on_error: 'stop',
        },
        {
          id: 'n2',
          kind: 'delay',
          label: '延时等待',
          x: 360,
          y: 200,
          config: { seconds: 5 },
          on_error: 'stop',
        },
      ],
    });
    const drive = makeDrive({ drive_id: 'drv-99' });
    const task = makeTask({ id: 'task-42' });

    const driveNode = createNodeForDraft(draft, 'drive_pull_tree', [drive], [task]);
    expect(driveNode.x).toBe(620);
    expect(driveNode.y).toBe(160);
    expect(driveNode.config.drive_id).toBe('drv-99');

    const taskNode = createNodeForDraft(draft, 'task_sync', [drive], [task]);
    expect(taskNode.config.task_id).toBe('task-42');
  });

  it('auto-connects non-trigger nodes to selected node using appropriate source port', () => {
    const draft = makeWorkflow({
      nodes: [
        {
          id: 'c1',
          kind: 'condition',
          label: '条件判断',
          x: 100,
          y: 100,
          config: { rule: 'prev_has_changes', threshold: 1 },
          on_error: 'stop',
        },
      ],
      edges: [],
    });

    const actionNode = createNodeForDraft(draft, 'notify_message', [], []);
    const afterAction = appendNodeToDraft(draft, actionNode, 'c1');
    expect(afterAction.nodes).toHaveLength(2);
    expect(afterAction.edges).toHaveLength(1);
    expect(afterAction.edges[0]).toMatchObject({
      source: 'c1',
      source_port: 'true',
      target: actionNode.id,
    });

    // Trigger nodes should never be auto-wired as targets
    const triggerNode = createNodeForDraft(draft, 'trigger_cron', [], []);
    const afterTrigger = appendNodeToDraft(draft, triggerNode, 'c1');
    expect(afterTrigger.nodes).toHaveLength(2);
    expect(afterTrigger.edges).toHaveLength(0);
  });

  it('prevents self-loops, trigger targets, and duplicate edges in connectNodesInDraft', () => {
    const draft = makeWorkflow({
      nodes: [
        {
          id: 't1',
          kind: 'trigger_manual',
          label: '手动触发',
          x: 40,
          y: 100,
          config: {},
          on_error: 'stop',
        },
        {
          id: 'a1',
          kind: 'notify_message',
          label: '推送消息',
          x: 340,
          y: 100,
          config: { title: 'Hi', body: 'Done' },
          on_error: 'continue',
        },
      ],
      edges: [],
    });

    // Self-loop rejected
    expect(connectNodesInDraft(draft, 't1', 'out', 't1')).toBe(draft);
    // Connecting into a trigger rejected
    expect(connectNodesInDraft(draft, 'a1', 'out', 't1')).toBe(draft);
    // Valid connection added
    const connected = connectNodesInDraft(draft, 't1', 'out', 'a1');
    expect(connected.edges).toHaveLength(1);
    // Duplicate connection rejected
    expect(connectNodesInDraft(connected, 't1', 'out', 'a1')).toBe(connected);
  });

  it('formats webhook trigger URLs with revealed or masked tokens and strips trailing slashes', () => {
    expect(
      buildWebhookTriggerUrl('https://strm.example.com///', 'http://localhost', 'wf-1', 'tok/a+b')
    ).toBe('https://strm.example.com/api/workflows/wf-1/trigger?token=tok%2Fa%2Bb');

    expect(buildWebhookTriggerUrl('', 'http://localhost:8080/', 'wf-2', '')).toBe(
      'http://localhost:8080/api/workflows/wf-2/trigger?token=<已隐藏，点击重置获取新密钥>'
    );
  });
});
