import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { MediaMigrationRule } from '../../../types/mediaCatalog';
import { RuleEditorModal } from './RuleEditorModal';
import { emptyDraft } from './ruleHelpers';

const TASKS = [
  { id: 't1', name: '追新动漫' },
  { id: 't2', name: '完结动漫' },
] as never[];

describe('RuleEditorModal', () => {
  it('renders edit title and conditional preferred_groups and quiet_days fields', () => {
    const onDraftChange = vi.fn();
    const onGroupsTextChange = vi.fn();
    const onClose = vi.fn();
    const onSave = vi.fn();

    const preferredDraft: MediaMigrationRule = {
      ...emptyDraft(TASKS),
      id: 'rule-1',
      name: '编辑规则',
      version_policy: 'preferred_groups',
    };

    const { rerender } = render(
      <RuleEditorModal
        open={true}
        draft={preferredDraft}
        groupsText="LoliHouse"
        saving={false}
        tasks={TASKS}
        onDraftChange={onDraftChange}
        onGroupsTextChange={onGroupsTextChange}
        onClose={onClose}
        onSave={onSave}
      />
    );

    expect(screen.getByText('编辑自动归档规则')).toBeInTheDocument();
    fireEvent.change(screen.getByPlaceholderText(/LoliHouse/), {
      target: { value: 'LoliHouse, ANi' },
    });
    expect(onGroupsTextChange).toHaveBeenCalledWith('LoliHouse, ANi');

    const quietDraft: MediaMigrationRule = {
      ...preferredDraft,
      version_policy: 'any_version_quiet_days',
      quiet_days: 5,
    };

    rerender(
      <RuleEditorModal
        open={true}
        draft={quietDraft}
        groupsText=""
        saving={true}
        tasks={TASKS}
        onDraftChange={onDraftChange}
        onGroupsTextChange={onGroupsTextChange}
        onClose={onClose}
        onSave={onSave}
      />
    );

    fireEvent.change(screen.getByDisplayValue('5'), { target: { value: '10' } });
    expect(onDraftChange).toHaveBeenCalledWith(expect.objectContaining({ quiet_days: 10 }));
    expect(screen.getByText('保存规则').closest('button')).toBeDisabled();
  });
});
