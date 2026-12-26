import { afterEach, describe, expect, it, vi } from 'vitest';
import { copyToClipboard } from './clipboard';

describe('copyToClipboard', () => {
  const originalClipboard = navigator.clipboard;
  const originalExecCommand = document.execCommand;

  afterEach(() => {
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      writable: true,
      value: originalClipboard,
    });
    document.execCommand = originalExecCommand;
    document.body.innerHTML = '';
  });

  it('uses navigator.clipboard.writeText when available and returns true', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      writable: true,
      value: { writeText },
    });

    const ok = await copyToClipboard('http://192.168.1.10:8686/api/webhook/emby');
    expect(ok).toBe(true);
    expect(writeText).toHaveBeenCalledWith('http://192.168.1.10:8686/api/webhook/emby');
  });

  it('falls back to hidden textarea + execCommand on non-HTTPS origins where navigator.clipboard is unavailable', async () => {
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      writable: true,
      value: undefined,
    });

    const triggerBtn = document.createElement('button');
    triggerBtn.textContent = 'Copy';
    document.body.appendChild(triggerBtn);
    triggerBtn.focus();
    expect(document.activeElement).toBe(triggerBtn);

    let copiedValue = '';
    document.execCommand = vi.fn().mockImplementation((cmd: string) => {
      if (cmd === 'copy') {
        const ta = document.querySelector('textarea');
        copiedValue = ta?.value ?? '';
        return true;
      }
      return false;
    });

    const ok = await copyToClipboard('lan-http-secret-token');
    expect(ok).toBe(true);
    expect(copiedValue).toBe('lan-http-secret-token');
    expect(document.querySelector('textarea')).toBeNull();
    expect(document.activeElement).toBe(triggerBtn);
  });

  it('falls back to execCommand when navigator.clipboard.writeText rejects', async () => {
    const writeText = vi.fn().mockRejectedValue(new Error('NotAllowedError'));
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      writable: true,
      value: { writeText },
    });
    document.execCommand = vi.fn().mockReturnValue(true);

    const ok = await copyToClipboard('fallback-after-reject');
    expect(ok).toBe(true);
    expect(writeText).toHaveBeenCalledWith('fallback-after-reject');
    expect(document.execCommand).toHaveBeenCalledWith('copy');
  });

  it('returns false without throwing when both Clipboard API and execCommand fail', async () => {
    const writeText = vi.fn().mockRejectedValue(new Error('NotAllowedError'));
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      writable: true,
      value: { writeText },
    });
    document.execCommand = vi.fn().mockReturnValue(false);

    const ok = await copyToClipboard('cannot-copy');
    expect(ok).toBe(false);
    expect(document.querySelector('textarea')).toBeNull();
  });

  it('returns false and cleans up textarea when execCommand throws or is unavailable', async () => {
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      writable: true,
      value: undefined,
    });
    document.execCommand = vi.fn().mockImplementation(() => {
      throw new Error('execCommand blocked');
    });

    const thrownResult = await copyToClipboard('throw-case');
    expect(thrownResult).toBe(false);
    expect(document.querySelector('textarea')).toBeNull();

    document.execCommand = undefined as unknown as typeof document.execCommand;
    const missingResult = await copyToClipboard('missing-exec');
    expect(missingResult).toBe(false);
    expect(document.querySelector('textarea')).toBeNull();
  });

  it('returns false safely when document.body is unavailable in fallback path', async () => {
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      writable: true,
      value: undefined,
    });
    const bodySpy = vi
      .spyOn(document, 'body', 'get')
      .mockReturnValue(null as unknown as HTMLElement);
    try {
      const ok = await copyToClipboard('no-body');
      expect(ok).toBe(false);
    } finally {
      bodySpy.mockRestore();
    }
  });

  it('normalizes nullish runtime input and handles non-HTMLElement activeElement and pre-detached textarea', async () => {
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      writable: true,
      value: undefined,
    });

    const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    document.body.appendChild(svg);
    const activeElSpy = vi.spyOn(document, 'activeElement', 'get').mockReturnValue(svg);

    let seenValue: string | null = null;
    document.execCommand = vi.fn().mockImplementation(() => {
      const ta = document.querySelector('textarea');
      seenValue = ta?.value ?? null;
      ta?.remove();
      return true;
    });

    try {
      const ok = await copyToClipboard(undefined as unknown as string);
      expect(ok).toBe(true);
      expect(seenValue).toBe('');
      expect(document.querySelector('textarea')).toBeNull();
    } finally {
      activeElSpy.mockRestore();
    }
  });

  it('never throws when appendChild or activeElement focus restoration fails and coerces non-strings', async () => {
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      writable: true,
      value: undefined,
    });

    const btn = document.createElement('button');
    document.body.appendChild(btn);
    btn.focus();
    vi.spyOn(btn, 'focus').mockImplementation(() => {
      throw new Error('focus blocked');
    });

    let copied = '';
    document.execCommand = vi.fn().mockImplementation(() => {
      copied = document.querySelector('textarea')?.value ?? '';
      return true;
    });

    const ok = await copyToClipboard(12345 as unknown as string);
    expect(ok).toBe(true);
    expect(copied).toBe('12345');

    const appendSpy = vi.spyOn(document.body, 'appendChild').mockImplementation(() => {
      throw new Error('DOM mutation blocked');
    });
    try {
      expect(await copyToClipboard('blocked')).toBe(false);
    } finally {
      appendSpy.mockRestore();
    }
  });
});
