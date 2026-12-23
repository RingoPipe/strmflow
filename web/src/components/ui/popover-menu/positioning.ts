export const DEFAULT_POPOVER_POSITIONING = {
  side: 'bottom',
  align: 'end',
  sideOffset: 4,
  collisionPadding: 8,
} as const;

const EXPLICIT_Z_INDEX_PATTERN = /(?:^|\s)z-(?:\d+|\[[^\]]+\]|auto)(?=\s|$)/;

export function resolvePopoverContentClassName(className = ''): string {
  const zIndexCls = EXPLICIT_Z_INDEX_PATTERN.test(className) ? '' : 'z-[80]';
  return `${zIndexCls} focus:outline-none data-[state=open]:animate-popover-in data-[state=closed]:animate-popover-out ${className}`.trim();
}
