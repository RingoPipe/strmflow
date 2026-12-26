import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import {
  CustomStreamCapSection,
  ManualStreamInput,
  StreamModeHeader,
  StreamPolicyWarning,
} from './StreamPolicyControls';

describe('StreamPolicyControls', () => {
  describe('StreamModeHeader', () => {
    it('renders auto/manual toggles, custom labels, cap toggle chevron, and invokes callbacks', async () => {
      const user = userEvent.setup();
      const onSelectAuto = vi.fn();
      const onSelectManual = vi.fn();
      const onToggleCap = vi.fn();

      const { rerender } = render(
        <StreamModeHeader
          autoLabel="自动探顶"
          manualLabel="自定义并发"
          isManual={false}
          onSelectAuto={onSelectAuto}
          onSelectManual={onSelectManual}
          capOpen={false}
          onToggleCap={onToggleCap}
        />
      );

      const autoBtn = screen.getByRole('button', { name: '自动探顶' });
      const manualBtn = screen.getByRole('button', { name: '自定义并发' });
      const capBtn = screen.getByRole('button', { name: /高级上限/ });

      expect(autoBtn).toHaveClass('text-ink-info');
      expect(manualBtn).not.toHaveClass('text-ink-info');
      expect(capBtn).toHaveTextContent('高级上限');
      expect(capBtn.querySelector('svg.lucide-chevron-right')).toBeInTheDocument();

      await user.click(manualBtn);
      expect(onSelectManual).toHaveBeenCalledTimes(1);

      await user.click(autoBtn);
      expect(onSelectAuto).toHaveBeenCalledTimes(1);

      await user.click(capBtn);
      expect(onToggleCap).toHaveBeenCalledTimes(1);

      rerender(
        <StreamModeHeader
          autoLabel="自动适配"
          isManual={true}
          onSelectAuto={onSelectAuto}
          onSelectManual={onSelectManual}
          showCapToggle={false}
          capOpen={true}
          onToggleCap={onToggleCap}
        />
      );

      expect(screen.getByRole('button', { name: '手动指定' })).toHaveClass('text-ink-info');
      expect(screen.queryByRole('button', { name: /高级上限/ })).not.toBeInTheDocument();
    });

    it('shows expanded chevron and exposes accessible toggle/disclosure ARIA attributes', async () => {
      const user = userEvent.setup();
      const onToggleCap = vi.fn();
      const { rerender } = render(
        <StreamModeHeader
          autoLabel="自动适配"
          isManual={false}
          onSelectAuto={vi.fn()}
          onSelectManual={vi.fn()}
          capOpen={false}
          capControlsId="cap-panel-1"
          onToggleCap={onToggleCap}
        />
      );

      expect(screen.getByRole('group', { name: '并发策略模式' })).toBeInTheDocument();
      expect(screen.getByRole('button', { name: '自动适配' })).toHaveAttribute(
        'aria-pressed',
        'true'
      );
      expect(screen.getByRole('button', { name: '手动指定' })).toHaveAttribute(
        'aria-pressed',
        'false'
      );

      const collapsedCapBtn = screen.getByRole('button', { name: /高级上限/ });
      expect(collapsedCapBtn).toHaveAttribute('aria-expanded', 'false');
      expect(collapsedCapBtn).not.toHaveAttribute('aria-controls');

      collapsedCapBtn.focus();
      await user.keyboard('{Enter}');
      expect(onToggleCap).toHaveBeenCalledTimes(1);

      rerender(
        <StreamModeHeader
          autoLabel="自动适配"
          isManual={true}
          onSelectAuto={vi.fn()}
          onSelectManual={vi.fn()}
          capOpen={true}
          capControlsId="cap-panel-1"
          onToggleCap={onToggleCap}
        />
      );

      expect(screen.getByRole('button', { name: '自动适配' })).toHaveAttribute(
        'aria-pressed',
        'false'
      );
      expect(screen.getByRole('button', { name: '手动指定' })).toHaveAttribute(
        'aria-pressed',
        'true'
      );

      const capBtn = screen.getByRole('button', { name: /高级上限/ });
      expect(capBtn).toHaveTextContent('高级上限');
      expect(capBtn).toHaveAttribute('aria-expanded', 'true');
      expect(capBtn).toHaveAttribute('aria-controls', 'cap-panel-1');
      expect(capBtn.querySelector('svg.lucide-chevron-right')).toHaveClass('rotate-90');
    });
  });

  describe('ManualStreamInput', () => {
    it('renders accessible spinbutton with min/max, optional per-account load, and clamps invalid inputs to 1', () => {
      const onChange = vi.fn();
      const { rerender } = render(
        <ManualStreamInput
          ariaLabel="手动指定下载流数"
          value={12}
          effCap={32}
          perAccountLoad="3.0/号"
          onChange={onChange}
        />
      );

      const input = screen.getByRole('spinbutton', { name: '手动指定下载流数' });
      expect(input).toHaveValue(12);
      expect(input).toHaveAttribute('min', '1');
      expect(input).toHaveAttribute('max', '32');
      expect(input).toHaveAccessibleDescription(/上限 32 流/);
      expect(screen.getByText('3.0/号')).toBeInTheDocument();
      expect(screen.getByText(/上限 32 流/)).toBeInTheDocument();

      fireEvent.change(input, { target: { value: '18' } });
      expect(onChange).toHaveBeenLastCalledWith(18);

      fireEvent.change(input, { target: { value: '0' } });
      expect(onChange).toHaveBeenLastCalledWith(1);

      fireEvent.change(input, { target: { value: '-9' } });
      expect(onChange).toHaveBeenLastCalledWith(1);

      fireEvent.change(input, { target: { value: '' } });
      expect(onChange).toHaveBeenLastCalledWith(1);

      rerender(
        <ManualStreamInput ariaLabel="手动指定下载流数" value={4} effCap={16} onChange={onChange} />
      );
      expect(screen.queryByText(/均摊/)).not.toBeInTheDocument();
    });
  });

  describe('CustomStreamCapSection', () => {
    it('toggles custom cap checkbox and clamps custom cap spinbutton to [1, hardCap]', async () => {
      const user = userEvent.setup();
      const onStreamCapChange = vi.fn();

      const { rerender } = render(
        <CustomStreamCapSection
          checkboxLabel="自定义下载流上限"
          inputAriaLabel="自定义下载流上限"
          hasCustomCap={false}
          streamCap={0}
          recCap={24}
          hardCap={48}
          onStreamCapChange={onStreamCapChange}
        />
      );

      const checkbox = screen.getByRole('checkbox', { name: '自定义下载流上限' });
      expect(checkbox).not.toBeChecked();
      expect(
        screen.queryByRole('spinbutton', { name: '自定义下载流上限' })
      ).not.toBeInTheDocument();

      await user.click(checkbox);
      expect(onStreamCapChange).toHaveBeenLastCalledWith(24);

      rerender(
        <CustomStreamCapSection
          checkboxLabel="自定义下载流上限"
          inputAriaLabel="自定义下载流上限"
          hasCustomCap={true}
          streamCap={24}
          recCap={24}
          hardCap={48}
          onStreamCapChange={onStreamCapChange}
        />
      );

      const capInput = screen.getByRole('spinbutton', { name: '自定义下载流上限' });
      expect(capInput).toHaveValue(24);
      expect(capInput).toHaveAttribute('min', '1');
      expect(capInput).toHaveAttribute('max', '48');
      expect(capInput).toHaveAccessibleDescription(/硬上限 48/);
      expect(screen.getByText(/硬上限 48/)).toBeInTheDocument();

      fireEvent.change(capInput, { target: { value: '120' } });
      expect(onStreamCapChange).toHaveBeenLastCalledWith(48);

      fireEvent.change(capInput, { target: { value: '0' } });
      expect(onStreamCapChange).toHaveBeenLastCalledWith(1);

      fireEvent.change(capInput, { target: { value: '36' } });
      expect(onStreamCapChange).toHaveBeenLastCalledWith(36);

      await user.click(screen.getByRole('checkbox', { name: '自定义下载流上限' }));
      expect(onStreamCapChange).toHaveBeenLastCalledWith(0);
    });
  });

  describe('StreamPolicyWarning', () => {
    it('renders nothing for empty text and renders accessible status banner for non-empty text', () => {
      const { container, rerender } = render(<StreamPolicyWarning text="" />);
      expect(container).toBeEmptyDOMElement();

      rerender(<StreamPolicyWarning text="高于推荐上限 16 流，可能触发限流" />);
      const banner = screen.getByRole('status');
      expect(banner).toHaveAttribute('aria-live', 'polite');
      expect(banner).toHaveAttribute('aria-atomic', 'true');
      expect(banner).toHaveTextContent('高于推荐上限 16 流，可能触发限流');
    });
  });

  describe('boundary aria-invalid signaling', () => {
    it('sets aria-invalid when manual stream or custom cap exceeds effective cap', () => {
      const { rerender } = render(
        <ManualStreamInput ariaLabel="手动指定拉取流数" value={20} effCap={16} onChange={vi.fn()} />
      );
      expect(screen.getByRole('spinbutton', { name: '手动指定拉取流数' })).toHaveAttribute(
        'aria-invalid',
        'true'
      );

      rerender(
        <CustomStreamCapSection
          checkboxLabel="自定义拉取流上限"
          inputAriaLabel="自定义拉取流上限"
          hasCustomCap={true}
          streamCap={50}
          recCap={16}
          hardCap={36}
          onStreamCapChange={vi.fn()}
        />
      );
      expect(screen.getByRole('spinbutton', { name: '自定义拉取流上限' })).toHaveAttribute(
        'aria-invalid',
        'true'
      );
    });
  });

  describe('accessibility', () => {
    it('has zero axe-core violations for controls', async () => {
      const { container } = render(
        <main>
          <h1>流控控件</h1>
          <StreamModeHeader
            autoLabel="自动适配"
            isManual={true}
            onSelectAuto={vi.fn()}
            onSelectManual={vi.fn()}
            capOpen={true}
            onToggleCap={vi.fn()}
          />
          <ManualStreamInput
            ariaLabel="手动指定拉取流数"
            value={8}
            effCap={16}
            perAccountLoad="4.0/号"
            onChange={vi.fn()}
          />
          <CustomStreamCapSection
            checkboxLabel="自定义流上限"
            inputAriaLabel="自定义拉取流上限"
            hasCustomCap={true}
            streamCap={20}
            recCap={16}
            hardCap={36}
            onStreamCapChange={vi.fn()}
          />
          <StreamPolicyWarning text="高于推荐上限 16 流" />
        </main>
      );

      const results = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(results.violations).toEqual([]);
    });
  });
});
