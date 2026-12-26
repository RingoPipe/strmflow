function fallbackCopyText(text: string): boolean {
  if (typeof document === 'undefined' || !document.body) {
    return false;
  }

  const activeEl = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const textarea = document.createElement('textarea');
  textarea.value = text;
  textarea.readOnly = true;
  textarea.setAttribute('aria-hidden', 'true');
  textarea.tabIndex = -1;
  textarea.style.position = 'fixed';
  textarea.style.top = '-9999px';
  textarea.style.left = '-9999px';
  textarea.style.opacity = '0';
  textarea.style.pointerEvents = 'none';

  try {
    document.body.appendChild(textarea);
    textarea.focus({ preventScroll: true });
    textarea.select();
    textarea.setSelectionRange(0, text.length);
    return typeof document.execCommand === 'function' && Boolean(document.execCommand('copy'));
  } catch {
    return false;
  } finally {
    if (textarea.parentNode) {
      textarea.parentNode.removeChild(textarea);
    }
    if (activeEl && activeEl.isConnected && typeof activeEl.focus === 'function') {
      try {
        activeEl.focus({ preventScroll: true });
      } catch {
        // Ignore focus restoration errors in restricted environments
      }
    }
  }
}

/**
 * Copies text to the clipboard using the async Clipboard API when available,
 * falling back to a hidden textarea + execCommand('copy') on non-HTTPS origins.
 * Never throws; returns true on success and false if both methods fail.
 */
export async function copyToClipboard(text: string): Promise<boolean> {
  const value = text == null ? '' : String(text);
  if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(value);
      return true;
    } catch {
      // Fall through to legacy textarea fallback on non-HTTPS or permission-denied contexts.
    }
  }
  return fallbackCopyText(value);
}
