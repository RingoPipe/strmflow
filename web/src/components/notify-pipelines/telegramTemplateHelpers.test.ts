import { describe, expect, it } from 'vitest';
import {
  cloneInlineButtonRows,
  getBlankTemplate,
  getDefaultInlineButtons,
  getPresetTemplate,
  inlineButtonsEqual,
  normalizeTelegramParseMode,
  renderTelegramTemplatePreview,
  resolveInlineButtonsPreview,
  type PreviewInlineButton,
  type TelegramTemplateEventKey,
} from './telegramTemplateHelpers';

describe('telegramTemplateHelpers', () => {
  it('normalizes rich and standard telegram parse modes', () => {
    expect(normalizeTelegramParseMode(undefined)).toBe('rich');
    expect(normalizeTelegramParseMode('')).toBe('rich');
    expect(normalizeTelegramParseMode('rich')).toBe('rich');
    expect(normalizeTelegramParseMode('RICH_HTML')).toBe('rich');
    expect(normalizeTelegramParseMode('rich-markdown')).toBe('rich');
    expect(normalizeTelegramParseMode('html')).toBe('standard');
    expect(normalizeTelegramParseMode('standard')).toBe('standard');
    expect(normalizeTelegramParseMode('markdownv2')).toBe('standard');
  });

  it('returns preset and blank templates across events and modes', () => {
    const events: TelegramTemplateEventKey[] = [
      'realtime_strm',
      'sync_task',
      'emby_event',
      'circuit_breaker',
    ];
    for (const event of events) {
      expect(getPresetTemplate('compact', event, 'rich')).toContain('<p>');
      expect(getPresetTemplate('minimal', event, 'rich')).toContain('<p>');
      expect(getPresetTemplate('detailed', event, 'rich')).toContain('<p>');
      expect(getPresetTemplate('compact', event, 'standard')).toContain('<b>');
      expect(getPresetTemplate('minimal', event, 'standard')).toContain('<b>');
      expect(getPresetTemplate('detailed', event, 'standard')).toContain('<b>');
      expect(getBlankTemplate(event, 'rich')).toContain('<footer>');
      expect(getBlankTemplate(event, 'standard')).toContain('<i>');
    }
  });

  it('renders template previews with nested conditionals, raw HTML vars, and escaping', () => {
    const template = [
      '<b>{{title}}</b>',
      '{{#if rating}}Score: {{rating}}{{else}}No rating{{/if}}',
      '{{#if hdr_range}}HDR: {{hdr_range}}{{else}}SDR{{/if}}',
      '{{#if has_ids}}{{#if tmdb_id}}TMDB={{tmdb_id}}{{/if}}{{/if}}',
      '{{quality_html}}',
      '{{missing_var}}',
    ].join('\n');

    const episodePreview = renderTelegramTemplatePreview(template, 'emby_event', 'episode');
    expect(episodePreview).toContain('<b>葬送的芙莉莲</b>');
    expect(episodePreview).toContain('Score: 8.9/10');
    expect(episodePreview).toContain('SDR');
    expect(episodePreview).toContain('TMDB=209867');
    expect(episodePreview).toContain('<code>WEB-DL 1080p</code>');
    expect(episodePreview).not.toContain('{{missing_var}}');

    const moviePreview = renderTelegramTemplatePreview(template, 'emby_event', 'movie');
    expect(moviePreview).toContain('HDR: DoVi');

    const unclosed = renderTelegramTemplatePreview('{{#if title}}keep', 'emby_event', 'episode');
    expect(unclosed).toBe('{{#if title}}keep');
  });

  it('manages inline button defaults, cloning, and equality', () => {
    const defaults = getDefaultInlineButtons('emby_event');
    expect(defaults).toHaveLength(2);
    expect(getDefaultInlineButtons('sync_task')).toEqual([]);

    const cloned = cloneInlineButtonRows(defaults);
    expect(inlineButtonsEqual(defaults, cloned)).toBe(true);

    cloned[0][0].text = 'Changed';
    expect(inlineButtonsEqual(defaults, cloned)).toBe(false);
    expect(inlineButtonsEqual(defaults, [])).toBe(false);
    expect(
      inlineButtonsEqual(
        [[{ text: 'A', url: 'https://a.test' }]],
        [
          [
            { text: 'A', url: 'https://a.test' },
            { text: 'B', url: 'https://b.test' },
          ],
        ]
      )
    ).toBe(false);
  });

  it('resolves inline button previews and filters invalid URLs', () => {
    const rows: PreviewInlineButton[][] = [
      [
        { text: 'Play {{title}}', url: '{{emby_url}}', style: 'primary' },
        { text: 'Open TG', url: 'tg://resolve?domain=strmflow' },
        { text: 'Invalid JS', url: 'javascript:alert(1)' },
        { text: 'Spaces', url: 'https://example.com/has space' },
        { text: 'Fifth truncated', url: 'https://example.com/5' },
      ],
      [{ text: '{{#if hdr_range}}HDR{{/if}}', url: 'https://example.com/hdr' }],
    ];

    const resolved = resolveInlineButtonsPreview(rows, 'emby_event', 'episode');
    expect(resolved).toEqual([
      [
        {
          text: 'Play 葬送的芙莉莲',
          url: 'https://emby.example.com/web/index.html#!/item?id=102488',
          style: 'primary',
        },
        {
          text: 'Open TG',
          url: 'tg://resolve?domain=strmflow',
          style: '',
        },
      ],
    ]);
  });
});
