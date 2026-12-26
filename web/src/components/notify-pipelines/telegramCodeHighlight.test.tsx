import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { highlightTelegramTemplate } from './telegramCodeHighlight';

describe('highlightTelegramTemplate', () => {
  it('returns an empty-string placeholder array for empty input', () => {
    expect(highlightTelegramTemplate('')).toEqual(['']);
  });

  it('returns plain text untouched when there are no tokens or tags', () => {
    expect(highlightTelegramTemplate('plain text only')).toEqual(['plain text only']);
  });

  it('highlights template variables and control blocks with distinct classes', () => {
    const source = '{{#if title}}Title: {{title}}{{else}}Untitled{{/if}}';
    const { container } = render(<pre>{highlightTelegramTemplate(source)}</pre>);

    expect(container.textContent).toBe(source);

    const spans = Array.from(container.querySelectorAll('span'));
    const ctrlTexts = spans
      .filter((el) => el.className.includes('text-fuchsia-700'))
      .map((el) => el.textContent);
    const varTexts = spans
      .filter((el) => el.className.includes('text-amber-700'))
      .map((el) => el.textContent);

    expect(ctrlTexts).toEqual(['{{#if title}}', '{{else}}', '{{/if}}']);
    expect(varTexts).toEqual(['{{title}}']);
  });

  it('highlights HTML tags with double-quoted, single-quoted, unquoted, boolean, and trailing-space attributes', () => {
    const source =
      '<a href="https://example.com" data-x=\'1\' rel=noopener disabled  >Link</a><br/>';
    const { container } = render(<pre>{highlightTelegramTemplate(source)}</pre>);

    expect(container.textContent).toBe(source);

    const tagNames = Array.from(container.querySelectorAll('span.text-sky-700')).map(
      (el) => el.textContent
    );
    expect(tagNames).toEqual(['a', 'a', 'br']);

    const attrNames = Array.from(container.querySelectorAll('span.text-violet-600')).map(
      (el) => el.textContent
    );
    expect(attrNames).toEqual(['href', 'data-x', 'rel', 'disabled']);

    const attrValues = Array.from(container.querySelectorAll('span.text-emerald-700')).map(
      (el) => el.textContent
    );
    expect(attrValues).toEqual(['"https://example.com"', "'1'", 'noopener']);
  });

  it('preserves surrounding plain text and malformed unclosed tokens verbatim', () => {
    const source = 'before <b >bold</b> {{unclosed <not a tag> after';
    const { container } = render(<pre>{highlightTelegramTemplate(source)}</pre>);
    expect(container.textContent).toBe(source);
  });
});
