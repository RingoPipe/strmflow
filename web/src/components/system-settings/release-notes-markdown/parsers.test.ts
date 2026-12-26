import { describe, expect, it } from 'vitest';
import { parseMarkdownBlocks } from './blockParser';
import { parseInlineLink, parseInlineTokens } from './inlineParser';

describe('release-notes-markdown parsers', () => {
  it('parses balanced-parenthesis links and rejects invalid link syntax', () => {
    expect(parseInlineLink('[Docs](https://example.com/a_(b)) tail', 0)).toEqual({
      label: 'Docs',
      href: 'https://example.com/a_(b)',
      end: 33,
    });
    expect(parseInlineLink('[Bad](ftp://example.com)', 0)).toBeNull();
    expect(parseInlineLink('[Empty](http://)', 0)).toBeNull();
    expect(parseInlineLink('[NoHost](https:///path)', 0)).toBeNull();
    expect(parseInlineLink('[Space](https://example.com/a b)', 0)).toBeNull();
    expect(parseInlineLink('[Unclosed](https://example.com/a', 0)).toBeNull();
    expect(parseInlineLink('[Nested [tag](https://example.com)', 0)).toBeNull();
  });

  it('tokenizes mixed inline code, bold, links, and plain text', () => {
    expect(
      parseInlineTokens('Run `cmd` with **bold** and [site](https://example.com) now')
    ).toEqual([
      { type: 'text', value: 'Run ' },
      { type: 'code', value: 'cmd' },
      { type: 'text', value: ' with ' },
      { type: 'strong', value: 'bold' },
      { type: 'text', value: ' and ' },
      { type: 'link', label: 'site', href: 'https://example.com' },
      { type: 'text', value: ' now' },
    ]);
    expect(parseInlineTokens('Unclosed `code and **bold')).toEqual([
      { type: 'text', value: 'Unclosed `code and **bold' },
    ]);
  });

  it('parses CRLF markdown into headings, lists, paragraphs, and unclosed code fences', () => {
    const markdown = [
      '## Heading',
      'First line',
      'second line',
      '- item a',
      '* item b',
      '1. step one',
      '```sh',
      'echo hello',
    ].join('\r\n');

    expect(parseMarkdownBlocks(markdown)).toEqual([
      { type: 'heading', level: 2, content: 'Heading' },
      { type: 'paragraph', content: 'First line second line' },
      { type: 'ul', items: ['item a', 'item b'] },
      { type: 'ol', items: ['step one'] },
      { type: 'code', content: 'echo hello' },
    ]);
  });
});
