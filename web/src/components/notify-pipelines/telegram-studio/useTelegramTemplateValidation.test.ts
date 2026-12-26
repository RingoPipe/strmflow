import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { integrationsApi, type TelegramTemplateValidationResult } from '../../../api/integrations';
import { useTelegramTemplateValidation } from './useTelegramTemplateValidation';

vi.mock('../../../api/integrations', () => ({
  integrationsApi: {
    validateTelegramTemplate: vi.fn(),
  },
}));

const mockedApi = vi.mocked(integrationsApi);

function makeValidationResult(
  overrides: Partial<TelegramTemplateValidationResult> = {}
): TelegramTemplateValidationResult {
  return {
    valid: true,
    standard_errors: [],
    rich_errors: [],
    warnings: [],
    previews: [],
    ...overrides,
  };
}

describe('useTelegramTemplateValidation', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.clearAllMocks();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('debounces validation requests and ignores superseded responses', async () => {
    let resolveFirst!: (val: TelegramTemplateValidationResult) => void;
    let resolveSecond!: (val: TelegramTemplateValidationResult) => void;

    mockedApi.validateTelegramTemplate
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveFirst = resolve;
          })
      )
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveSecond = resolve;
          })
      );

    const { result, rerender } = renderHook(
      (props: Parameters<typeof useTelegramTemplateValidation>[0]) =>
        useTelegramTemplateValidation(props),
      {
        initialProps: {
          open: true,
          event: 'emby_event',
          preset: 'compact',
          stdDraft: 'first',
          richDraft: '<p>first</p>',
        },
      }
    );

    expect(result.current.validating).toBe(true);
    await act(async () => {
      vi.advanceTimersByTime(280);
    });
    expect(mockedApi.validateTelegramTemplate).toHaveBeenCalledTimes(1);

    // Supersede with a second draft before the first response arrives
    rerender({
      open: true,
      event: 'emby_event',
      preset: 'compact',
      stdDraft: 'second',
      richDraft: '<p>second</p>',
    });
    await act(async () => {
      vi.advanceTimersByTime(280);
    });
    expect(mockedApi.validateTelegramTemplate).toHaveBeenCalledTimes(2);

    // Resolve stale first response; it must be ignored
    const staleResult = makeValidationResult({
      valid: false,
      standard_errors: [{ line: 1, column: 1, severity: 'error', message: 'Stale error' }],
    });
    await act(async () => {
      resolveFirst(staleResult);
      await Promise.resolve();
    });
    expect(result.current.validation).toBeNull();
    expect(result.current.validating).toBe(true);

    // Resolve latest response
    const freshResult = makeValidationResult({ valid: true });
    await act(async () => {
      resolveSecond(freshResult);
      await Promise.resolve();
    });
    expect(result.current.validation).toEqual(freshResult);
    expect(result.current.validating).toBe(false);
    expect(result.current.validationError).toBe('');
  });

  it('surfaces validation API errors and resets cleanly when closed', async () => {
    mockedApi.validateTelegramTemplate.mockRejectedValueOnce(new Error('后端校验服务超时'));

    const { result, rerender } = renderHook(
      (props: Parameters<typeof useTelegramTemplateValidation>[0]) =>
        useTelegramTemplateValidation(props),
      {
        initialProps: {
          open: true,
          event: 'realtime_strm',
          preset: 'compact',
          stdDraft: 'draft',
          richDraft: '<p>draft</p>',
        },
      }
    );

    await act(async () => {
      vi.advanceTimersByTime(280);
      await Promise.resolve();
    });

    expect(result.current.validating).toBe(false);
    expect(result.current.validation).toBeNull();
    expect(result.current.validationError).toBe('后端校验服务超时');

    // Closing the studio clears stale validation error and validating state
    rerender({
      open: false,
      event: 'realtime_strm',
      preset: 'compact',
      stdDraft: 'draft',
      richDraft: '<p>draft</p>',
    });
    expect(result.current.validating).toBe(false);
    expect(result.current.validation).toBeNull();
    expect(result.current.validationError).toBe('');
  });

  it('rejects malformed validation payloads and aborts in-flight requests on close', async () => {
    let capturedSignal: AbortSignal | undefined;
    mockedApi.validateTelegramTemplate
      .mockResolvedValueOnce(null as unknown as TelegramTemplateValidationResult)
      .mockImplementationOnce((_payload, opts) => {
        capturedSignal = opts?.signal;
        return new Promise(() => {});
      });

    const { result, rerender } = renderHook(
      (props: Parameters<typeof useTelegramTemplateValidation>[0]) =>
        useTelegramTemplateValidation(props),
      {
        initialProps: {
          open: true,
          event: 'emby_event',
          preset: 'compact',
          stdDraft: 'v1',
          richDraft: '<p>v1</p>',
        },
      }
    );

    await act(async () => {
      vi.advanceTimersByTime(280);
      await Promise.resolve();
    });

    expect(result.current.validation).toBeNull();
    expect(result.current.validationError).toBe('校验接口返回格式异常，请稍后重试');

    rerender({
      open: true,
      event: 'emby_event',
      preset: 'compact',
      stdDraft: 'v2',
      richDraft: '<p>v2</p>',
    });
    await act(async () => {
      vi.advanceTimersByTime(280);
    });
    expect(capturedSignal?.aborted).toBe(false);

    rerender({
      open: false,
      event: 'emby_event',
      preset: 'compact',
      stdDraft: 'v2',
      richDraft: '<p>v2</p>',
    });
    expect(capturedSignal?.aborted).toBe(true);
  });
});
