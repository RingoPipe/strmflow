import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { UnsavedChangesBar } from './UnsavedChangesBar';

describe('UnsavedChangesBar', () => {
  it('renders nothing when dirty is false', () => {
    const { container } = render(
      <UnsavedChangesBar dirty={false} onDiscard={vi.fn()} onSave={vi.fn()} />
    );
    expect(container).toBeEmptyDOMElement();
    expect(screen.queryByRole('region', { name: '未保存修改操作栏' })).not.toBeInTheDocument();
  });

  it('renders region landmark with default labels, invokes onDiscard and onSave, and passes axe', async () => {
    const user = userEvent.setup();
    const onDiscard = vi.fn();
    const onSave = vi.fn();

    const { container } = render(<UnsavedChangesBar dirty onDiscard={onDiscard} onSave={onSave} />);

    const region = screen.getByRole('region', { name: '未保存修改操作栏' });
    expect(region).toBeInTheDocument();
    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-live', 'polite');
    expect(status).toHaveTextContent('当前页面有未保存的修改');

    await user.click(screen.getByRole('button', { name: '放弃修改' }));
    expect(onDiscard).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '保存当前设置' }));
    expect(onSave).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports custom labels and disables actions while saving', async () => {
    const user = userEvent.setup();
    const onDiscard = vi.fn();
    const onSave = vi.fn();

    const { rerender } = render(
      <UnsavedChangesBar
        dirty
        message="存储配置已变更"
        discardLabel="重置"
        saveLabel="应用更改"
        onDiscard={onDiscard}
        onSave={onSave}
      />
    );

    expect(screen.getByText('存储配置已变更')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '重置' })).toBeEnabled();
    expect(screen.getByRole('button', { name: '应用更改' })).toBeEnabled();

    rerender(
      <UnsavedChangesBar
        dirty
        saving
        message="存储配置已变更"
        discardLabel="重置"
        saveLabel="应用更改"
        onDiscard={onDiscard}
        onSave={onSave}
      />
    );

    const discardBtn = screen.getByRole('button', { name: '重置' });
    const saveBtn = screen.getByRole('button', { name: '保存中...' });
    expect(screen.getByRole('status')).toHaveTextContent('存储配置已变更，正在保存中');
    expect(discardBtn).toBeDisabled();
    expect(saveBtn).toBeDisabled();

    await user.click(discardBtn);
    await user.click(saveBtn);
    expect(onDiscard).not.toHaveBeenCalled();
    expect(onSave).not.toHaveBeenCalled();
  });
});
