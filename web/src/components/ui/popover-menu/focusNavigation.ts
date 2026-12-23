export const TABBABLE_SELECTOR = [
  'a[href]',
  'area[href]',
  'button:not([disabled])',
  'input:not([disabled]):not([type="hidden"])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  'iframe',
  'summary',
  '[tabindex]:not([tabindex="-1"])',
  '[contenteditable]:not([contenteditable="false"])',
].join(', ');

const CHECKED_RADIO_ITEM_SELECTOR =
  '[role="menuitemradio"][aria-checked="true"]:not([data-disabled]):not([aria-disabled="true"]):not(:disabled)';

const ENABLED_MENU_ITEM_SELECTOR =
  '[role="menuitem"]:not([data-disabled]):not([aria-disabled="true"]):not(:disabled), [role="menuitemradio"]:not([data-disabled]):not([aria-disabled="true"]):not(:disabled), [role="menuitemcheckbox"]:not([data-disabled]):not([aria-disabled="true"]):not(:disabled)';

export function isTabbable(el: HTMLElement, excludeRoot: HTMLElement | null): boolean {
  if (excludeRoot?.contains(el)) return false;
  if (el.tabIndex < 0) return false;
  if (el.matches(':disabled')) return false;
  if (window.getComputedStyle(el).visibility === 'hidden') return false;
  for (let cur: HTMLElement | null = el; cur; cur = cur.parentElement) {
    if (
      cur.hidden ||
      cur.hasAttribute('inert') ||
      cur.getAttribute('aria-hidden') === 'true' ||
      window.getComputedStyle(cur).display === 'none'
    ) {
      return false;
    }
  }
  return true;
}

export function findAdjacentTabbable(
  triggerEl: HTMLElement | null,
  direction: 1 | -1,
  excludeRoot: HTMLElement | null
): HTMLElement | null {
  if (!triggerEl) return null;
  const candidates = Array.from(document.querySelectorAll<HTMLElement>(TABBABLE_SELECTOR)).filter(
    (el) => el === triggerEl || isTabbable(el, excludeRoot)
  );
  const idx = candidates.indexOf(triggerEl);
  if (idx === -1) return null;
  return candidates[idx + direction] ?? null;
}

export function findInitialFocusMenuItem(content: HTMLElement | null): HTMLElement | null {
  return (
    content?.querySelector<HTMLElement>(CHECKED_RADIO_ITEM_SELECTOR) ??
    content?.querySelector<HTMLElement>(ENABLED_MENU_ITEM_SELECTOR) ??
    null
  );
}
