import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { HeaderThemeMenu } from './HeaderThemeMenu';

describe('HeaderThemeMenu', () => {
  it('opens theme menu, switches between system mode and preset themes, and shows active radio state', async () => {
    const user = userEvent.setup();
    const onSelectTheme = vi.fn();
    const onSelectSystemTheme = vi.fn();

    const { rerender } = render(
      <HeaderThemeMenu
        dark={false}
        theme="fog-light"
        systemTheme="carbon-dark"
        onSelectTheme={onSelectTheme}
        onSelectSystemTheme={onSelectSystemTheme}
      />
    );

    const trigger = screen.getByRole('button', { name: /浅灰白.*选择主题配色/ });
    await user.click(trigger);

    const systemOption = await screen.findByRole('menuitemradio', { name: /跟随系统/ });
    expect(systemOption).toHaveAttribute('aria-checked', 'false');
    expect(systemOption).toHaveTextContent('深邃炭');

    const fogOption = screen.getByRole('menuitemradio', { name: /浅灰白/ });
    expect(fogOption).toHaveAttribute('aria-checked', 'true');

    await user.click(systemOption);
    expect(onSelectSystemTheme).toHaveBeenCalledTimes(1);

    rerender(
      <HeaderThemeMenu
        dark
        theme="carbon-dark"
        themeMode="system"
        onSelectTheme={onSelectTheme}
        onSelectSystemTheme={onSelectSystemTheme}
      />
    );

    const autoTrigger = screen.getByRole('button', { name: /自动 · 深邃炭/ });
    await user.click(autoTrigger);

    const checkedSystem = await screen.findByRole('menuitemradio', { name: /跟随系统/ });
    expect(checkedSystem).toHaveAttribute('aria-checked', 'true');
    expect(checkedSystem).toHaveTextContent('深邃炭');

    await user.click(screen.getByRole('menuitemradio', { name: /柔雾白/ }));
    expect(onSelectTheme).toHaveBeenCalledWith('mist-light');
  });

  it('omits 跟随系统 when onSelectSystemTheme is not provided and falls back via dark prop', async () => {
    const user = userEvent.setup();
    const onSelectTheme = vi.fn();

    render(<HeaderThemeMenu dark onSelectTheme={onSelectTheme} />);

    await user.click(screen.getByRole('button', { name: /石墨暗.*选择主题配色/ }));

    expect(screen.queryByRole('menuitemradio', { name: /跟随系统/ })).not.toBeInTheDocument();
    expect(screen.getByRole('menuitemradio', { name: /石墨暗/ })).toHaveAttribute(
      'aria-checked',
      'true'
    );
  });
});
