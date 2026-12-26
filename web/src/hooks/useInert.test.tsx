import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { useInert } from './useInert';

function InertHarness({ inert }: { inert: boolean }) {
  const ref = useInert(inert);
  return (
    <div>
      <button type="button">outside</button>
      <section ref={ref} data-testid="inert-region">
        <button type="button">inside</button>
      </section>
    </div>
  );
}

describe('useInert', () => {
  it('applies and removes inert property and attribute when toggled', () => {
    const { rerender } = render(<InertHarness inert={true} />);
    const region = screen.getByTestId('inert-region');

    expect(region.inert).toBe(true);
    expect(region.hasAttribute('inert')).toBe(true);

    rerender(<InertHarness inert={false} />);
    expect(region.inert).toBe(false);
    expect(region.hasAttribute('inert')).toBe(false);

    rerender(<InertHarness inert={true} />);
    expect(region.inert).toBe(true);
    expect(region.hasAttribute('inert')).toBe(true);
  });

  it('blurs activeElement inside the region when becoming inert, without blurring outside focus', () => {
    const { rerender } = render(<InertHarness inert={false} />);
    const insideButton = screen.getByRole('button', { name: 'inside' });
    const outsideButton = screen.getByRole('button', { name: 'outside' });

    insideButton.focus();
    expect(document.activeElement).toBe(insideButton);
    const insideBlurSpy = vi.spyOn(insideButton, 'blur');

    rerender(<InertHarness inert={true} />);
    expect(insideBlurSpy).toHaveBeenCalledTimes(1);
    expect(document.activeElement).not.toBe(insideButton);
    insideBlurSpy.mockRestore();

    rerender(<InertHarness inert={false} />);
    outsideButton.focus();
    expect(document.activeElement).toBe(outsideButton);
    const outsideBlurSpy = vi.spyOn(outsideButton, 'blur');

    rerender(<InertHarness inert={true} />);
    expect(outsideBlurSpy).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(outsideButton);
    outsideBlurSpy.mockRestore();
  });

  it('handles detached null refs safely without throwing when inert changes', () => {
    function ConditionalRegion({ mounted, inert }: { mounted: boolean; inert: boolean }) {
      const ref = useInert(inert);
      return mounted ? <div ref={ref} data-testid="cond-region" /> : null;
    }

    const { rerender } = render(<ConditionalRegion mounted={false} inert={false} />);
    expect(() => rerender(<ConditionalRegion mounted={false} inert={true} />)).not.toThrow();

    rerender(<ConditionalRegion mounted={true} inert={true} />);
    const region = screen.getByTestId('cond-region');
    expect(region.inert).toBe(true);
    expect(region.hasAttribute('inert')).toBe(true);

    expect(() => rerender(<ConditionalRegion mounted={false} inert={false} />)).not.toThrow();
  });

  it('clears inert on the previous DOM node when the callback ref moves to a different element', () => {
    function SwitchableRegion({ target, inert }: { target: 'a' | 'b'; inert: boolean }) {
      const ref = useInert(inert);
      return (
        <div>
          <div ref={target === 'a' ? ref : undefined} data-testid="region-a" />
          <div ref={target === 'b' ? ref : undefined} data-testid="region-b" />
        </div>
      );
    }

    const { rerender } = render(<SwitchableRegion target="a" inert={true} />);
    const regionA = screen.getByTestId('region-a');
    const regionB = screen.getByTestId('region-b');

    expect(regionA.inert).toBe(true);
    expect(regionA.hasAttribute('inert')).toBe(true);
    expect(Boolean(regionB.inert)).toBe(false);
    expect(regionB.hasAttribute('inert')).toBe(false);

    rerender(<SwitchableRegion target="b" inert={true} />);
    expect(regionA.inert).toBe(false);
    expect(regionA.hasAttribute('inert')).toBe(false);
    expect(regionB.inert).toBe(true);
    expect(regionB.hasAttribute('inert')).toBe(true);
  });

  it('clears inert attribute on unmount even when the ref callback was attached manually', () => {
    const manualNode = document.createElement('div');
    document.body.appendChild(manualNode);

    function ManualHarness({ inert }: { inert: boolean }) {
      const ref = useInert(inert);
      ref(manualNode);
      return null;
    }

    try {
      const { unmount } = render(<ManualHarness inert={true} />);
      expect(manualNode.inert).toBe(true);
      expect(manualNode.hasAttribute('inert')).toBe(true);

      unmount();
      expect(manualNode.inert).toBe(false);
      expect(manualNode.hasAttribute('inert')).toBe(false);
    } finally {
      manualNode.remove();
    }
  });
});
