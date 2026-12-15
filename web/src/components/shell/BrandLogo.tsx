import { memo } from 'react';
import { useBrandIcon } from '../../stores/brandIconStore';
import { getBrandIconPreset, type BrandIconId, type BrandIconPalette } from './brandIcons';

interface BrandLogoProps {
  className?: string;
  variant?: BrandIconId;
}

function renderPaletteGroup(palette: BrandIconPalette, className: string) {
  return (
    <g className={className}>
      {palette.border ? (
        <rect
          x="1"
          y="1"
          width="62"
          height="62"
          rx="14"
          fill={palette.bg}
          stroke={palette.border}
          strokeWidth="2"
        />
      ) : (
        <rect width="64" height="64" rx="15" fill={palette.bg} />
      )}
      {palette.paths.map((item, idx) => (
        <path key={idx} d={item.d} fill={item.fill} />
      ))}
    </g>
  );
}

export const BrandLogo = memo(function BrandLogo({
  className = 'h-8 w-8',
  variant,
}: BrandLogoProps) {
  const activeIcon = useBrandIcon();
  const preset = getBrandIconPreset(variant ?? activeIcon);

  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 64 64"
      fill="none"
      aria-hidden="true"
      data-brand-icon={preset.id}
      className={`shrink-0 ${className}`}
    >
      {renderPaletteGroup(preset.light, 'dark:hidden')}
      {renderPaletteGroup(preset.dark, 'hidden dark:inline')}
    </svg>
  );
});
