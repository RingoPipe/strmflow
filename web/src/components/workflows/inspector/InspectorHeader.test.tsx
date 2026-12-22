import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { TabPanel } from '../../ui/UnderlineTabs';
import { InspectorHeader } from './InspectorHeader';

function ControlledInspectorTabs({ onRefresh = vi.fn() }: { onRefresh?: () => void }) {
  const [mode, setMode] = useState<'inspector' | 'runs'>('inspector');
  return (
    <div>
      <InspectorHeader
        rightMode={mode}
        runCount={3}
        idPrefix="wf-insp"
        onSetRightMode={setMode}
        onRefreshRuns={onRefresh}
      />
      <TabPanel id={`wf-insp-panel-${mode}`} labelledBy={`wf-insp-tab-${mode}`}>
        {mode === 'inspector' ? '属性配置内容' : '执行历史列表'}
      </TabPanel>
    </div>
  );
}

describe('InspectorHeader', () => {
  it('exposes ARIA tablist/tab/tabpanel semantics, supports Arrow navigation, and passes axe audit', async () => {
    const user = userEvent.setup();
    const { container } = render(<ControlledInspectorTabs />);

    expect(screen.getByRole('tablist', { name: '工作流检查器视图' })).toBeInTheDocument();
    const inspectorTab = screen.getByRole('tab', { name: '节点配置' });
    const runsTab = screen.getByRole('tab', { name: /运行记录/ });

    expect(inspectorTab).toHaveAttribute('aria-selected', 'true');
    expect(inspectorTab).toHaveAttribute('aria-controls', 'wf-insp-panel-inspector');
    expect(runsTab).toHaveAttribute('aria-selected', 'false');
    expect(runsTab).not.toHaveAttribute('aria-controls');
    expect(screen.getByRole('tabpanel', { name: '节点配置' })).toHaveTextContent('属性配置内容');

    await user.tab();
    expect(inspectorTab).toHaveFocus();
    await user.keyboard('{ArrowRight}');
    expect(runsTab).toHaveFocus();
    expect(runsTab).toHaveAttribute('aria-selected', 'true');
    expect(runsTab).toHaveAttribute('aria-controls', 'wf-insp-panel-runs');
    expect(screen.getByRole('tabpanel', { name: /运行记录/ })).toHaveTextContent('执行历史列表');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
