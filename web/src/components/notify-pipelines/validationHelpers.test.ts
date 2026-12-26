import { describe, expect, it } from 'vitest';
import { makeConfig } from '../../test/fixtures';
import type { OutboundWebhookConfig } from '../../types/config';
import {
  extractApiMessage,
  extractWebhookTestResults,
  isRedactedSecretSentinel,
  isSafeTelegramButtonUrl,
  isSensitiveHeaderName,
  normalizeSecretForSubmit,
  normalizeTelegramValidationResult,
  sanitizeChannelDraftForSubmit,
  sanitizeHeadersForSubmit,
  sanitizeOutboundWebhookForSubmit,
  validateCustomHeaders,
  validateHttpEndpointUrl,
  validateTemplatePayload,
} from './validationHelpers';

function makeWebhook(overrides: Partial<OutboundWebhookConfig> = {}): OutboundWebhookConfig {
  return {
    id: 'wh-1',
    name: 'Hook',
    enabled: true,
    url: 'https://example.com/hook',
    timeout_seconds: 30,
    secret: '',
    format: 'native_json',
    notify_unmatched: true,
    expand_folder_delete: false,
    headers: {},
    custom_body_template: '',
    path_mappings: [],
    regex_mappings: [],
    ...overrides,
  };
}

describe('validationHelpers', () => {
  it('validates http/https endpoint URLs and rejects unsafe schemes and control characters', () => {
    expect(
      validateHttpEndpointUrl('https://api.example.com/hook?a=1', { required: true })
    ).toBeUndefined();
    expect(
      validateHttpEndpointUrl('http://127.0.0.1:9000/webhook', { required: true })
    ).toBeUndefined();
    expect(validateHttpEndpointUrl('', { required: false })).toBeUndefined();

    expect(
      validateHttpEndpointUrl('   ', { required: true, requiredMessage: '请填写接收 URL' })
    ).toBe('请填写接收 URL');
    expect(validateHttpEndpointUrl('javascript:alert(1)', { required: true })).toContain('http://');
    expect(validateHttpEndpointUrl('file:///etc/passwd', { required: true })).toContain('http://');
    expect(validateHttpEndpointUrl('ftp://example.com/a', { required: true })).toContain('http://');
    expect(validateHttpEndpointUrl('not-a-url', { required: true })).toContain('格式无效');
    expect(validateHttpEndpointUrl('https://example.com/a b', { required: true })).toContain(
      '空格'
    );
    expect(validateHttpEndpointUrl('https://example.com/\r\n', { required: true })).toContain(
      '控制字符'
    );
  });

  it('validates custom HTTP header names and values against injection', () => {
    expect(validateCustomHeaders(undefined)).toBeUndefined();
    expect(
      validateCustomHeaders({
        Authorization: 'Bearer tok',
        'X-Custom-Header_1': 'ok',
      })
    ).toBeUndefined();

    expect(validateCustomHeaders({ '   ': 'val' })).toContain('不能为空');
    expect(validateCustomHeaders({ 'Bad Header': 'val' })).toContain('非法字符');
    expect(validateCustomHeaders({ 'X-Inject:foo': 'val' })).toContain('非法字符');
    expect(validateCustomHeaders({ 'X-Test': 'line1\r\nX-Evil: 1' })).toContain('换行或控制字符');
    expect(validateCustomHeaders({ 'X-Test': 'abc\u0000def' })).toContain('换行或控制字符');
  });

  it('validates payload templates for required content, null bytes, and compact nested JSON', () => {
    expect(validateTemplatePayload('{"action":"{{ACTION}}"}', { required: true })).toBeUndefined();
    expect(
      validateTemplatePayload('{"msg_type":"text","content":{"text":"{{title}}\\n{{content}}"}}', {
        required: true,
      })
    ).toBeUndefined();
    expect(
      validateTemplatePayload('{"msgtype":"text","text":{"content":"{{title}}\\n{{content}}"}}', {
        required: true,
      })
    ).toBeUndefined();
    expect(
      validateTemplatePayload('{"event":{"action":"{{ACTION}}"}}', { required: false })
    ).toBeUndefined();
    expect(validateTemplatePayload('', { required: false })).toBeUndefined();
    expect(validateTemplatePayload('   ', { required: false })).toBeUndefined();
    expect(
      validateTemplatePayload('   ', { required: true, requiredMessage: '请填写自定义 Body 模板' })
    ).toBe('请填写自定义 Body 模板');
    expect(validateTemplatePayload('hello\u0000world')).toContain('空字节');
  });

  it('validates Telegram inline button URLs against unsafe schemes while allowing template expressions', () => {
    expect(isSafeTelegramButtonUrl('')).toBe(true);
    expect(isSafeTelegramButtonUrl('https://emby.example.com/item/1')).toBe(true);
    expect(isSafeTelegramButtonUrl('http://127.0.0.1:8096')).toBe(true);
    expect(isSafeTelegramButtonUrl('tg://resolve?domain=strmflow')).toBe(true);
    expect(isSafeTelegramButtonUrl('{{emby_url}}')).toBe(true);
    expect(isSafeTelegramButtonUrl('{{ emby_url }}')).toBe(true);
    expect(isSafeTelegramButtonUrl('{{#if emby_url}}{{emby_url}}{{else}}{{tmdb_url}}{{/if}}')).toBe(
      true
    );
    expect(
      isSafeTelegramButtonUrl('{{#if emby_url}}https://emby.test{{else}}https://tmdb.org{{/if}}')
    ).toBe(true);
    expect(isSafeTelegramButtonUrl('javascript:alert(1)')).toBe(false);
    expect(isSafeTelegramButtonUrl('data:text/html,<h1>x</h1>')).toBe(false);
    expect(isSafeTelegramButtonUrl('vbscript:msgbox(1)')).toBe(false);
    expect(isSafeTelegramButtonUrl('file:///etc/passwd')).toBe(false);
    expect(isSafeTelegramButtonUrl('{{#if emby_url}}javascript:alert(1){{/if}}')).toBe(false);
    expect(isSafeTelegramButtonUrl('https://example.com/\nfoo')).toBe(false);
  });

  it('normalizes redacted secrets and sensitive headers without clobbering stored values', () => {
    expect(isRedactedSecretSentinel('[REDACTED]')).toBe(true);
    expect(isRedactedSecretSentinel('  [redacted] ')).toBe(true);
    expect(isRedactedSecretSentinel('real-secret')).toBe(false);
    expect(isSensitiveHeaderName('Authorization')).toBe(true);
    expect(isSensitiveHeaderName('X-Api-Key')).toBe(true);
    expect(isSensitiveHeaderName('Content-Type')).toBe(false);

    expect(normalizeSecretForSubmit('[REDACTED]')).toBe('');
    expect(normalizeSecretForSubmit('new-secret', true)).toBe('');
    expect(normalizeSecretForSubmit('new-secret', false)).toBe('new-secret');

    expect(
      sanitizeHeadersForSubmit({
        Authorization: '[REDACTED]',
        'X-Custom': '[REDACTED]',
        '  X-Token  ': '[REDACTED]',
      })
    ).toEqual({
      Authorization: '',
      'X-Custom': '[REDACTED]',
      'X-Token': '',
    });

    const cfg = makeConfig();
    const sanitizedDraft = sanitizeChannelDraftForSubmit({
      telegram: {
        ...cfg.telegram,
        bot_token: '[REDACTED]',
        tmdb_api_key: 'temp-key',
        clear_tmdb_api_key: true,
      },
      wechat: {
        ...cfg.wechat,
        appsecret: '[REDACTED]',
        bot_webhook_key: 'live-bot-key',
      },
      custom_notify: {
        ...cfg.custom_notify,
        headers: { Authorization: '[REDACTED]', 'X-Source': 'strmflow' },
      },
    });

    expect(sanitizedDraft.telegram.bot_token).toBe('');
    expect(sanitizedDraft.telegram.tmdb_api_key).toBe('');
    expect(sanitizedDraft.wechat.appsecret).toBe('');
    expect(sanitizedDraft.wechat.bot_webhook_key).toBe('live-bot-key');
    expect(sanitizedDraft.custom_notify.headers).toEqual({
      Authorization: '',
      'X-Source': 'strmflow',
    });

    const sanitizedWebhook = sanitizeOutboundWebhookForSubmit(
      makeWebhook({
        secret: '[REDACTED]',
        headers: { 'X-Api-Token': '[REDACTED]', 'Content-Type': 'application/json' },
      })
    );
    expect(sanitizedWebhook.secret).toBe('');
    expect(sanitizedWebhook.headers).toEqual({
      'X-Api-Token': '',
      'Content-Type': 'application/json',
    });

    const clearedWebhook = sanitizeOutboundWebhookForSubmit(
      makeWebhook({ secret: 'should-clear', clear_secret: true })
    );
    expect(clearedWebhook.secret).toBe('');
  });

  it('defensively parses malformed API responses', () => {
    expect(extractApiMessage({ message: '已送达' }, 'fallback')).toBe('已送达');
    expect(extractApiMessage({ message: '   ' }, 'fallback')).toBe('fallback');
    expect(extractApiMessage(null, 'fallback')).toBe('fallback');
    expect(extractApiMessage({}, 'fallback')).toBe('fallback');

    expect(extractWebhookTestResults({ results: ['200 OK', '  '] })).toEqual({
      ok: true,
      message: '200 OK',
    });
    expect(extractWebhookTestResults({ results: [] })).toEqual({
      ok: true,
      message: '模拟推送已完成',
    });
    expect(extractWebhookTestResults(null)).toEqual({
      ok: false,
      error: '服务端返回了异常的测试响应',
    });
    expect(extractWebhookTestResults({ results: 'not-array' })).toEqual({
      ok: false,
      error: '服务端返回了异常的测试响应',
    });

    expect(normalizeTelegramValidationResult(null)).toBeNull();
    expect(normalizeTelegramValidationResult({})).toBeNull();
    expect(
      normalizeTelegramValidationResult({
        valid: true,
        standard_errors: [{ message: 'err', line: 2, column: 3, severity: 'error' }, null],
        rich_errors: 'bad',
        warnings: [{ message: 'warn' }],
        previews: [{ scenario: 'movie', label: 'Movie', standard_html: '<b>ok</b>' }],
      })
    ).toEqual({
      valid: false,
      standard_errors: [
        { line: 2, column: 3, severity: 'error', message: 'err', target: undefined },
      ],
      rich_errors: [],
      warnings: [{ line: 1, column: 1, severity: 'error', message: 'warn', target: undefined }],
      previews: [
        {
          scenario: 'movie',
          label: 'Movie',
          standard_html: '<b>ok</b>',
          rich_html: '',
          has_poster: false,
          has_buttons: false,
        },
      ],
    });
  });
});
