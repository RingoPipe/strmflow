import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { CanvasControls } from './CanvasControls';

describe('CanvasControls', () => {
  it('renders zoom percentage, controls, target-size classes, wires callbacks, and passes axe audit', async () => {
    const user = userEvent.setup();
    const onZoomBy = vi.fn();
    const onFitView = vi.fn();
    const onAutoLayout = vi.fn();
    const onPanBy = vi.fn();
    const parentPointerDown = vi.fn();

    const { container } = render(
      <div onPointerDown={parentPointerDown}>
        <CanvasControls
          zoom={0.85}
          onZoomBy={onZoomBy}
          onFitView={onFitView}
          onAutoLayout={onAutoLayout}
          onPanBy={onPanBy}
        />
      </div>
    );

    expect(screen.getByRole('toolbar', { name: '画布视图控制' })).toBeInTheDocument();
    expect(screen.getByText('85%')).toBeInTheDocument();
    const panGroup = screen.getByRole('group', { name: '画布平移控制' });
    expect(panGroup).toBeInTheDocument();
    expect(panGroup.className.split(/\s+/)).toContain('flex');
    expect(panGroup.className.split(/\s+/)).not.toContain('hidden');
    expect(panGroup.className.split(/\s+/)).not.toContain('sm:flex');
    expect(panGroup.className.split(/\s+/)).toContain('gap-1');
    expect(panGroup.parentElement?.className.split(/\s+/)).toContain('flex-wrap');
    expect(panGroup.parentElement?.className.split(/\s+/)).toContain('gap-1');

    const zoomOutBtn = screen.getByRole('button', { name: '缩小画布' });
    const zoomInBtn = screen.getByRole('button', { name: '放大画布' });
    const fitBtn = screen.getByRole('button', { name: '适配画布视野' });
    const layoutBtn = screen.getByRole('button', { name: '自动排版' });

    expect(zoomOutBtn.className).toContain('min-h-6');
    expect(zoomOutBtn.className).toContain('min-w-6');

    for (const label of ['向上平移画布', '向下平移画布', '向左平移画布', '向右平移画布']) {
      const panBtn = screen.getByRole('button', { name: label });
      expect(panBtn.className).toContain('h-7');
      expect(panBtn.className).toContain('w-7');
      expect(panBtn.className).toContain('min-h-6');
      expect(panBtn.className).toContain('min-w-6');
    }

    // Stops pointerDown propagation to prevent canvas panning
    fireEvent.pointerDown(zoomOutBtn);
    expect(parentPointerDown).not.toHaveBeenCalled();

    await user.click(zoomOutBtn);
    expect(onZoomBy).toHaveBeenLastCalledWith(-0.1);

    await user.click(zoomInBtn);
    expect(onZoomBy).toHaveBeenLastCalledWith(0.1);

    await user.click(fitBtn);
    expect(onFitView).toHaveBeenCalledTimes(1);

    await user.click(layoutBtn);
    expect(onAutoLayout).toHaveBeenCalledTimes(1);

    // Directional pan buttons: 40px default, 120px with shiftKey
    fireEvent.click(screen.getByRole('button', { name: '向上平移画布' }));
    expect(onPanBy).toHaveBeenLastCalledWith(0, 40, '向上平移画布');
    fireEvent.click(screen.getByRole('button', { name: '向上平移画布' }), { shiftKey: true });
    expect(onPanBy).toHaveBeenLastCalledWith(0, 120, '向上平移画布');

    fireEvent.click(screen.getByRole('button', { name: '向下平移画布' }));
    expect(onPanBy).toHaveBeenLastCalledWith(0, -40, '向下平移画布');
    fireEvent.click(screen.getByRole('button', { name: '向下平移画布' }), { shiftKey: true });
    expect(onPanBy).toHaveBeenLastCalledWith(0, -120, '向下平移画布');

    fireEvent.click(screen.getByRole('button', { name: '向左平移画布' }));
    expect(onPanBy).toHaveBeenLastCalledWith(40, 0, '向左平移画布');
    fireEvent.click(screen.getByRole('button', { name: '向左平移画布' }), { shiftKey: true });
    expect(onPanBy).toHaveBeenLastCalledWith(120, 0, '向左平移画布');

    fireEvent.click(screen.getByRole('button', { name: '向右平移画布' }));
    expect(onPanBy).toHaveBeenLastCalledWith(-40, 0, '向右平移画布');
    fireEvent.click(screen.getByRole('button', { name: '向右平移画布' }), { shiftKey: true });
    expect(onPanBy).toHaveBeenLastCalledWith(-120, 0, '向右平移画布');

    const results = await axe.run(container, {
      rules: {
        'color-contrast': { enabled: false },
        'label-content-name-mismatch': { enabled: false },
      },
    });
    expect(results.violations).toEqual([]);
  });
});
