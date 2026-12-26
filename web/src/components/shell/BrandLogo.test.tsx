import { act, render } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { resetBrandIconStoreForTest, setBrandIcon } from '../../stores/brandIconStore';
import { BRAND_ICON_PRESETS, DEFAULT_BRAND_ICON } from './brandIcons';
import { BrandLogo } from './BrandLogo';

describe('BrandLogo', () => {
  afterEach(() => {
    act(() => {
      resetBrandIconStoreForTest();
    });
  });

  it('renders the active store brand icon by default and updates when store changes', () => {
    const { container } = render(<BrandLogo />);

    const svg = container.querySelector('svg');
    expect(svg).not.toBeNull();
    expect(svg).toHaveAttribute('aria-hidden', 'true');
    expect(svg).toHaveAttribute('data-brand-icon', DEFAULT_BRAND_ICON);
    expect(svg).toHaveClass('shrink-0', 'h-8', 'w-8');

    const alternate = BRAND_ICON_PRESETS.find((preset) => preset.id !== DEFAULT_BRAND_ICON);
    expect(alternate).toBeDefined();

    act(() => {
      setBrandIcon(alternate!.id, { persistLocal: false });
    });

    expect(svg).toHaveAttribute('data-brand-icon', alternate!.id);
  });

  it('honors explicit variant override and custom className across bordered and borderless presets', () => {
    const borderedPreset = BRAND_ICON_PRESETS.find((preset) => Boolean(preset.light.border));
    const borderlessPreset = BRAND_ICON_PRESETS.find((preset) => !preset.dark.border);
    expect(borderedPreset).toBeDefined();
    expect(borderlessPreset).toBeDefined();

    const { container, rerender } = render(
      <BrandLogo variant={borderedPreset!.id} className="h-10 w-10" />
    );

    const svg = container.querySelector('svg');
    expect(svg).toHaveAttribute('data-brand-icon', borderedPreset!.id);
    expect(svg).toHaveClass('shrink-0', 'h-10', 'w-10');

    const lightGroup = container.querySelector('g.dark\\:hidden');
    const darkGroup = container.querySelector('g.hidden.dark\\:inline');
    expect(lightGroup).not.toBeNull();
    expect(darkGroup).not.toBeNull();
    expect(lightGroup?.querySelector('rect')).toHaveAttribute(
      'stroke',
      borderedPreset!.light.border
    );
    expect(lightGroup?.querySelectorAll('path')).toHaveLength(borderedPreset!.light.paths.length);

    rerender(<BrandLogo variant={borderlessPreset!.id} />);
    const updatedDarkRect = container.querySelector('g.hidden.dark\\:inline rect');
    expect(updatedDarkRect).not.toHaveAttribute('stroke');
    expect(updatedDarkRect).toHaveAttribute('fill', borderlessPreset!.dark.bg);
  });
});
