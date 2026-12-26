import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { SETTINGS_SECTIONS, type SettingsSection } from './systemSettingsTypes';
import { SystemSettingsNav } from './SystemSettingsNav';

function makeCleanDirtyMap(
  overrides: Partial<Record<SettingsSection, boolean>> = {}
): Record<SettingsSection, boolean> {
  return {
    auth: false,
    network: false,
    webhook: false,
    defaults: false,
    logging: false,
    update: false,
    backup: false,
    ...overrides,
  };
}

describe('SystemSettingsNav', () => {
  it('renders all sections with aria-current on the active item and invokes onSelectSection', async () => {
    const user = userEvent.setup();
    const onSelectSection = vi.fn();
    const scrollIntoView = vi.fn();
    const originalScrollIntoView = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = scrollIntoView;

    try {
      const { container } = render(
        <SystemSettingsNav
          activeSection="network"
          sectionDirty={makeCleanDirtyMap({ network: true, logging: true })}
          onSelectSection={onSelectSection}
        />
      );

      const nav = screen.getByRole('navigation', { name: '系统设置分组' });
      expect(nav).toBeInTheDocument();

      const buttons = screen.getAllByRole('button');
      expect(buttons).toHaveLength(SETTINGS_SECTIONS.length);

      const networkBtn = screen.getByRole('button', { name: /网络代理与限流/ });
      expect(networkBtn).toHaveAttribute('aria-current', 'page');
      expect(networkBtn).toHaveTextContent('（有未保存的修改）');

      const authBtn = screen.getByRole('button', { name: '常规与访问鉴权' });
      expect(authBtn).not.toHaveAttribute('aria-current');
      expect(authBtn).not.toHaveTextContent('（有未保存的修改）');

      const loggingBtn = screen.getByRole('button', { name: /日志文件策略/ });
      expect(loggingBtn).toHaveTextContent('（有未保存的修改）');

      await user.click(authBtn);
      expect(onSelectSection).toHaveBeenCalledWith('auth');
      expect(scrollIntoView).toHaveBeenCalledWith({ block: 'nearest', inline: 'nearest' });

      const axeResults = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(axeResults.violations).toEqual([]);
    } finally {
      Element.prototype.scrollIntoView = originalScrollIntoView;
    }
  });

  it('supports ArrowDown, ArrowUp, ArrowRight, ArrowLeft, Home, and End keyboard focus movement', async () => {
    const user = userEvent.setup();
    render(
      <SystemSettingsNav
        activeSection="auth"
        sectionDirty={makeCleanDirtyMap()}
        onSelectSection={vi.fn()}
      />
    );

    const buttons = screen.getAllByRole('button');
    buttons[0].focus();
    expect(buttons[0]).toHaveFocus();

    await user.keyboard('{ArrowDown}');
    expect(buttons[1]).toHaveFocus();

    await user.keyboard('{ArrowRight}');
    expect(buttons[2]).toHaveFocus();

    await user.keyboard('{ArrowLeft}');
    expect(buttons[1]).toHaveFocus();

    await user.keyboard('{End}');
    expect(buttons[buttons.length - 1]).toHaveFocus();

    await user.keyboard('{ArrowDown}');
    expect(buttons[0]).toHaveFocus();

    await user.keyboard('{ArrowUp}');
    expect(buttons[buttons.length - 1]).toHaveFocus();

    await user.keyboard('{Home}');
    expect(buttons[0]).toHaveFocus();
  });
});
