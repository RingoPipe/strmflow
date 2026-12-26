import { useState } from 'react';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { PathRule, RegexMappingRule } from '../../types/common';
import { integrationsApi } from '../../api/integrations';
import { installFetchRouter, jsonResponse } from '../../test/fixtures';
import { HeadersEditor, PathRulesEditor, RegexRulesEditor } from './RuleEditors';

describe('PathRulesEditor', () => {
  it('supports adding, editing, and removing path prefix rules with custom placeholders', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    function Harness() {
      const [rules, setRules] = useState<PathRule[]>([
        { from_prefix: '/gd/movies', to_prefix: '/mnt/movies' },
      ]);
      return (
        <PathRulesEditor
          rules={rules}
          fromPlaceholder="云端前缀"
          toPlaceholder="本地前缀"
          onChange={(next) => {
            setRules(next);
            onChangeSpy(next);
          }}
        />
      );
    }

    const { container } = render(<Harness />);

    const from1 = screen.getByLabelText('云端前缀 1');
    const to1 = screen.getByLabelText('本地前缀 1');
    expect(from1).toHaveValue('/gd/movies');
    expect(to1).toHaveValue('/mnt/movies');

    await user.clear(from1);
    await user.type(from1, '/gd/tv');
    await user.clear(to1);
    await user.type(to1, '/mnt/tv');

    expect(from1).toHaveValue('/gd/tv');
    expect(to1).toHaveValue('/mnt/tv');

    await user.click(screen.getByRole('button', { name: /添加前缀映射/ }));
    expect(screen.getByLabelText('云端前缀 2')).toHaveValue('');
    expect(screen.getByLabelText('本地前缀 2')).toHaveValue('');

    await user.type(screen.getByLabelText('云端前缀 2'), '/gd/anime');
    await user.type(screen.getByLabelText('本地前缀 2'), '/mnt/anime');

    await user.click(screen.getByRole('button', { name: '删除第 1 条前缀映射' }));
    expect(screen.queryByLabelText('云端前缀 2')).not.toBeInTheDocument();
    expect(screen.getByLabelText('云端前缀 1')).toHaveValue('/gd/anime');
    expect(screen.getByLabelText('本地前缀 1')).toHaveValue('/mnt/anime');
    expect(onChangeSpy).toHaveBeenLastCalledWith([
      { from_prefix: '/gd/anime', to_prefix: '/mnt/anime' },
    ]);

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('uses default placeholders and handles empty rule lists cleanly', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();

    const { container, rerender } = render(<PathRulesEditor rules={[]} onChange={onChange} />);

    expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /添加前缀映射/ }));
    expect(onChange).toHaveBeenCalledWith([{ from_prefix: '', to_prefix: '' }]);

    const threeRules: PathRule[] = [
      { from_prefix: '/a', to_prefix: '/x' },
      { from_prefix: '/b', to_prefix: '/y' },
      { from_prefix: '/c', to_prefix: '/z' },
    ];
    rerender(<PathRulesEditor rules={threeRules} onChange={onChange} />);

    expect(screen.getByLabelText('源路径前缀 1')).toHaveAttribute('placeholder', '源路径前缀');
    expect(screen.getByLabelText('目标路径前缀 1')).toHaveAttribute('placeholder', '目标路径前缀');
    container.querySelectorAll('svg').forEach((svg) => {
      expect(svg).toHaveAttribute('aria-hidden', 'true');
    });

    // Deleting middle item preserves surrounding items in order without mutating input array
    await user.click(screen.getByRole('button', { name: '删除第 2 条前缀映射' }));
    expect(onChange).toHaveBeenLastCalledWith([
      { from_prefix: '/a', to_prefix: '/x' },
      { from_prefix: '/c', to_prefix: '/z' },
    ]);
    expect(threeRules).toHaveLength(3);

    // Deleting last remaining rule yields an empty list
    rerender(
      <PathRulesEditor rules={[{ from_prefix: '/only', to_prefix: '/one' }]} onChange={onChange} />
    );
    const deleteBtn = screen.getByRole('button', { name: '删除第 1 条前缀映射' });
    deleteBtn.focus();
    await user.keyboard('{Enter}');
    expect(onChange).toHaveBeenLastCalledWith([]);
  });
});

describe('RegexRulesEditor', () => {
  it('renders tester by default with empty sharedRules and ignores stale out-of-order preview responses', async () => {
    const user = userEvent.setup();
    let resolveFirst!: (val: Response) => void;
    let resolveSecond!: (val: Response) => void;
    let callCount = 0;

    const calls = installFetchRouter({
      'POST /api/test/regex-preview': () => {
        callCount += 1;
        if (callCount === 1) {
          return new Promise<Response>((resolve) => {
            resolveFirst = resolve;
          });
        }
        if (callCount === 2) {
          return new Promise<Response>((resolve) => {
            resolveSecond = resolve;
          });
        }
        return jsonResponse({ output_path: '/ok.mkv', matched: true });
      },
    });

    const { container } = render(
      <RegexRulesEditor rules={[{ regex: '^/a/(.*)$', replacement: '/b/$1' }]} onChange={vi.fn()} />
    );

    container.querySelectorAll('svg').forEach((svg) => {
      expect(svg).toHaveAttribute('aria-hidden', 'true');
    });

    const testBtn = screen.getByRole('button', { name: /测试匹配/ });
    await user.click(testBtn);
    await user.click(testBtn);

    expect(calls).toHaveLength(2);
    expect(calls[0].body).toEqual({
      sample_path: '/my-drive/动漫/S01E01.mkv',
      shared_rules: [],
      rules: [{ regex: '^/a/(.*)$', replacement: '/b/$1' }],
    });

    // Second request finishes first, then stale first request resolves with error and must be ignored
    resolveSecond(jsonResponse({ output_path: '/newer/result.mkv', matched: true }));
    expect(await screen.findByText('/newer/result.mkv')).toBeInTheDocument();

    resolveFirst(jsonResponse({ error: '陈旧错误' }, 400));
    await waitFor(() => {
      expect(screen.getByText('/newer/result.mkv')).toBeInTheDocument();
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();

    // Out-of-order stale success must also be ignored when a newer request succeeds
    callCount = 0;
    await user.click(testBtn);
    await user.click(testBtn);
    resolveSecond(jsonResponse({ output_path: '/latest.mkv', matched: false }));
    expect(await screen.findByText('/latest.mkv')).toBeInTheDocument();
    resolveFirst(jsonResponse({ output_path: '/stale.mkv', matched: true }));
    await waitFor(() => {
      expect(screen.getByText('/latest.mkv')).toBeInTheDocument();
    });
    expect(screen.queryByText('/stale.mkv')).not.toBeInTheDocument();
  });

  it('supports adding, editing, and removing regex rules and hides tester when showTester is false', async () => {
    const user = userEvent.setup();

    function Harness() {
      const [rules, setRules] = useState<RegexMappingRule[]>([]);
      return <RegexRulesEditor rules={rules} onChange={setRules} showTester={false} />;
    }

    const { container } = render(<Harness />);

    expect(screen.queryByLabelText('测试路径')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /测试匹配/ })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /添加正则规则/ }));
    await user.click(screen.getByRole('button', { name: /添加正则规则/ }));

    await user.type(screen.getByLabelText('正则表达式 1'), '^/a/(.*)$');
    await user.type(screen.getByLabelText('替换值 1'), '/b/$1');
    await user.type(screen.getByLabelText('正则表达式 2'), '^/c/(.*)$');
    await user.type(screen.getByLabelText('替换值 2'), '/d/$1');

    await user.click(screen.getByRole('button', { name: '删除第 1 条正则规则' }));
    expect(screen.getByLabelText('正则表达式 1')).toHaveValue('^/c/(.*)$');
    expect(screen.getByLabelText('替换值 1')).toHaveValue('/d/$1');
    expect(screen.queryByLabelText('正则表达式 2')).not.toBeInTheDocument();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('previews matched, unmatched, and error responses while forwarding sharedRules', async () => {
    const user = userEvent.setup();
    let mode: 'match' | 'miss' | 'error' = 'match';
    const calls = installFetchRouter({
      'POST /api/test/regex-preview': () => {
        if (mode === 'error') {
          return jsonResponse({ error: '无效的正则表达式' }, 400);
        }
        if (mode === 'miss') {
          return { output_path: '/other/file.mkv', matched: false };
        }
        return { output_path: '/gd2/动漫/S01E01.mkv', matched: true };
      },
    });

    const sharedRules: RegexMappingRule[] = [{ regex: '^/shared/(.*)$', replacement: '/s/$1' }];
    const rules: RegexMappingRule[] = [{ regex: '^/my-drive/(.*)$', replacement: '/gd2/$1' }];

    const { container } = render(
      <RegexRulesEditor rules={rules} sharedRules={sharedRules} onChange={vi.fn()} showTester />
    );

    const sampleInput = screen.getByLabelText('测试路径');
    expect(sampleInput).toHaveValue('/my-drive/动漫/S01E01.mkv');

    const statusRegion = screen.getByRole('status');
    expect(statusRegion).toHaveAttribute('aria-live', 'polite');
    expect(statusRegion).toHaveAttribute('aria-atomic', 'true');
    expect(statusRegion).toHaveTextContent('');

    const testBtn = screen.getByRole('button', { name: /测试匹配/ });
    await user.click(testBtn);
    expect(await screen.findByText('[命中]')).toBeInTheDocument();
    expect(screen.getByText('/gd2/动漫/S01E01.mkv')).toBeInTheDocument();
    expect(screen.getByRole('status')).toBe(statusRegion);
    expect(statusRegion).toHaveTextContent('[命中]/gd2/动漫/S01E01.mkv');
    expect(document.activeElement).toBe(testBtn);
    expect(calls[0].body).toEqual({
      sample_path: '/my-drive/动漫/S01E01.mkv',
      shared_rules: sharedRules,
      rules,
    });

    mode = 'miss';
    await user.clear(sampleInput);
    await user.type(sampleInput, '/other/file.mkv');
    await user.click(testBtn);
    expect(await screen.findByText('[未命中]')).toBeInTheDocument();
    expect(screen.getByText('/other/file.mkv')).toBeInTheDocument();
    expect(statusRegion).toHaveTextContent('[未命中]/other/file.mkv');

    mode = 'error';
    await user.click(testBtn);
    const alertBanner = await screen.findByRole('alert');
    expect(alertBanner).toHaveTextContent('无效的正则表达式');
    expect(statusRegion).toHaveTextContent('');

    // Subsequent successful preview clears the prior error
    mode = 'match';
    await user.click(screen.getByRole('button', { name: /测试匹配/ }));
    await waitFor(() => {
      expect(screen.queryByText('无效的正则表达式')).not.toBeInTheDocument();
    });

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('ignores in-flight preview completion safely after unmount', async () => {
    const user = userEvent.setup();
    let resolvePreview!: (val: Response) => void;
    installFetchRouter({
      'POST /api/test/regex-preview': () =>
        new Promise<Response>((resolve) => {
          resolvePreview = resolve;
        }),
    });

    const { unmount } = render(
      <RegexRulesEditor rules={[{ regex: '^/a/(.*)$', replacement: '/b/$1' }]} onChange={vi.fn()} />
    );

    const testBtn = screen.getByRole('button', { name: /测试匹配/ });
    await user.click(testBtn);
    expect(testBtn).toHaveAttribute('aria-busy', 'true');

    unmount();
    resolvePreview(jsonResponse({ output_path: '/late.mkv', matched: true }));
    await Promise.resolve();
  });
});

describe('HeadersEditor', () => {
  it('adds unique header keys avoiding collisions, renames keys in order, edits values, and deletes rows', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    function Harness() {
      const [headers, setHeaders] = useState<Record<string, string>>({
        Authorization: 'Bearer tok',
        'X-Header-3': 'existing',
      });
      return (
        <HeadersEditor
          headers={headers}
          onChange={(next) => {
            setHeaders(next);
            onChangeSpy(next);
          }}
        />
      );
    }

    const { container } = render(<Harness />);

    expect(screen.getByLabelText('Header 名称 1')).toHaveValue('Authorization');
    expect(screen.getByLabelText('Header 值 1')).toHaveValue('Bearer tok');

    // Adding a header when length=2 would try X-Header-3, which collides -> picks X-Header-4
    await user.click(screen.getByRole('button', { name: /添加请求头/ }));
    expect(screen.getByLabelText('Header 名称 3')).toHaveValue('X-Header-4');
    expect(screen.getByLabelText('Header 值 3')).toHaveValue('');

    // Rename key 2 and update value 3
    const key2 = screen.getByLabelText('Header 名称 2');
    await user.clear(key2);
    await user.type(key2, 'X-Custom');
    await user.type(screen.getByLabelText('Header 值 3'), 'v4');

    expect(
      Object.keys(
        onChangeSpy.mock.calls[onChangeSpy.mock.calls.length - 1][0] as Record<string, string>
      )
    ).toEqual(['Authorization', 'X-Custom', 'X-Header-4']);

    // Delete first header
    await user.click(screen.getByRole('button', { name: '删除第 1 条请求头' }));
    expect(onChangeSpy).toHaveBeenLastCalledWith({
      'X-Custom': 'existing',
      'X-Header-4': 'v4',
    });

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('handles empty and nullish headers defensively and marks decorative icons aria-hidden', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();

    const { container, rerender } = render(<HeadersEditor headers={{}} onChange={onChange} />);
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
    container.querySelectorAll('svg').forEach((svg) => {
      expect(svg).toHaveAttribute('aria-hidden', 'true');
    });

    const addBtn = screen.getByRole('button', { name: /添加请求头/ });
    addBtn.focus();
    await user.keyboard('{Enter}');
    expect(onChange).toHaveBeenCalledWith({ 'X-Header-1': '' });

    rerender(
      <HeadersEditor headers={undefined as unknown as Record<string, string>} onChange={onChange} />
    );
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /添加请求头/ }));
    expect(onChange).toHaveBeenLastCalledWith({ 'X-Header-1': '' });
  });

  it('blocks duplicate key renames without data loss and announces both key and value errors with valid aria-describedby', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();

    const { container, rerender } = render(
      <HeadersEditor
        headers={{ Authorization: 'Bearer 1', Authorizatio: 'v1' }}
        onChange={onChange}
      />
    );

    // Attempt to rename Authorizatio -> Authorization (collides with row 1)
    const key2 = screen.getByLabelText('Header 名称 2');
    await user.type(key2, 'n');
    expect(onChange).not.toHaveBeenCalled();
    expect(key2).toHaveValue('Authorization');
    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('已存在');
    expect(key2).toHaveAttribute('aria-invalid', 'true');
    expect(key2).toHaveAttribute('aria-describedby', alert.id);

    // Blurring clears the local draft and collision error, reverting to committed key
    await user.tab();
    expect(key2).toHaveValue('Authorizatio');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();

    // External headers prop replacement (e.g., discard via UnsavedChangesBar) clears draft/error
    await user.type(key2, 'n');
    expect(screen.getByRole('alert')).toHaveTextContent('已存在');
    rerender(
      <HeadersEditor
        headers={{ Authorization: 'Bearer 1', Authorizatio: 'v1' }}
        onChange={onChange}
      />
    );
    expect(screen.getByLabelText('Header 名称 2')).toHaveValue('Authorizatio');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();

    // Case-insensitive duplicate, illegal token characters, and CRLF value on the same row
    rerender(
      <HeadersEditor
        headers={{
          Authorization: 'Bearer 1',
          authorization: 'Bearer 2',
          'Bad Header': 'line1\nline2',
        }}
        onChange={onChange}
      />
    );
    const alerts = screen.getAllByRole('alert');
    expect(alerts.some((el) => el.textContent?.includes('存在重复的请求头名称'))).toBe(true);
    expect(alerts.some((el) => el.textContent?.includes('请求头名称包含非法字符'))).toBe(true);
    expect(alerts.some((el) => el.textContent?.includes('请求头值不能包含换行符'))).toBe(true);

    const badKeyInput = screen.getByLabelText('Header 名称 3');
    const badValInput = screen.getByLabelText('Header 值 3');
    const keyErrId = badKeyInput.getAttribute('aria-describedby');
    const valErrId = badValInput.getAttribute('aria-describedby');
    expect(keyErrId).toBeTruthy();
    expect(valErrId).toBeTruthy();
    expect(keyErrId).not.toBe(valErrId);
    expect(document.getElementById(keyErrId!)).toHaveTextContent('请求头名称包含非法字符');
    expect(document.getElementById(valErrId!)).toHaveTextContent('请求头值不能包含换行符');
    expect(badKeyInput).toHaveAttribute('aria-invalid', 'true');
    expect(badValInput).toHaveAttribute('aria-invalid', 'true');

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('allows backspacing through colliding header keys and clearing a second key when empty key exists', async () => {
    const user = userEvent.setup();

    function ControlledHarness({ initial }: { initial: Record<string, string> }) {
      const [headers, setHeaders] = useState<Record<string, string>>(initial);
      return <HeadersEditor headers={headers} onChange={setHeaders} />;
    }

    const { unmount } = render(
      <ControlledHarness
        initial={{ Authorization: 'Bearer 1', 'Authorization-Backup': 'Bearer 2' }}
      />
    );

    // Backspacing "Authorization-Backup" through "Authorization" down to "Auth" must not get stuck
    const key2 = screen.getByLabelText('Header 名称 2');
    await user.click(key2);
    await user.keyboard('{Backspace}'.repeat(7)); // -> "Authorization" (collides)
    expect(key2).toHaveValue('Authorization');
    expect(screen.getByRole('alert')).toHaveTextContent('已存在');
    expect(screen.getByLabelText('Header 值 1')).toHaveValue('Bearer 1');

    // Continuing to backspace resolves the collision and commits the shorter key
    await user.keyboard('{Backspace}'.repeat(9)); // -> "Auth"
    expect(key2).toHaveValue('Auth');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByLabelText('Header 值 2')).toHaveValue('Bearer 2');

    unmount();

    // Clearing a second header key when another key is "" must not freeze
    render(<ControlledHarness initial={{ '': 'v1', 'X-Temp': 'v2' }} />);
    const secondKey = screen.getByLabelText('Header 名称 2');
    await user.clear(secondKey);
    expect(secondKey).toHaveValue('');
    expect(secondKey).toHaveAttribute('aria-invalid', 'true');

    await user.type(secondKey, 'X-New');
    expect(secondKey).toHaveValue('X-New');
    expect(secondKey).not.toHaveAttribute('aria-invalid');
  });
});

describe('RuleEditors boundary validation and tester keyboard/abort hardening', () => {
  it('announces invalid/duplicate PathRules including toError and dual-error rows without dangling aria-describedby', async () => {
    const onChange = vi.fn();
    const { container, rerender } = render(
      <PathRulesEditor rules={null as unknown as PathRule[]} onChange={onChange} />
    );
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument();

    rerender(
      <PathRulesEditor
        rules={[
          { from_prefix: '/gd/movies', to_prefix: '/mnt/movies' },
          { from_prefix: '/gd/movies', to_prefix: '/mnt/dup' },
          { from_prefix: '/gd/ok', to_prefix: '   ' },
          { from_prefix: '   ', to_prefix: '   ' },
        ]}
        onChange={onChange}
      />
    );

    const dupInput = screen.getByLabelText('源路径前缀 2');
    const toOnlyInput = screen.getByLabelText('目标路径前缀 3');
    const dualFromInput = screen.getByLabelText('源路径前缀 4');
    const dualToInput = screen.getByLabelText('目标路径前缀 4');

    expect(dupInput).toHaveAttribute('aria-invalid', 'true');
    expect(toOnlyInput).toHaveAttribute('aria-invalid', 'true');
    expect(dualFromInput).toHaveAttribute('aria-invalid', 'true');
    expect(dualToInput).toHaveAttribute('aria-invalid', 'true');

    const toOnlyErrId = toOnlyInput.getAttribute('aria-describedby');
    const dualFromErrId = dualFromInput.getAttribute('aria-describedby');
    const dualToErrId = dualToInput.getAttribute('aria-describedby');
    expect(toOnlyErrId).toBeTruthy();
    expect(dualFromErrId).toBeTruthy();
    expect(dualToErrId).toBeTruthy();
    expect(dualFromErrId).not.toBe(dualToErrId);

    expect(document.getElementById(toOnlyErrId!)).toHaveTextContent('目标路径前缀不能为空白字符');
    expect(document.getElementById(dualFromErrId!)).toHaveTextContent('源路径前缀不能为空');
    expect(document.getElementById(dualToErrId!)).toHaveTextContent('目标路径前缀不能为空白字符');

    const alerts = screen.getAllByRole('alert');
    expect(alerts).toHaveLength(4);

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('announces malformed and duplicate RegexRules, supports Enter preview, validates empty samplePath, and aborts in-flight preview on unmount', async () => {
    const user = userEvent.setup();
    let capturedSignal: AbortSignal | undefined;
    const previewSpy = vi
      .spyOn(integrationsApi, 'previewRegexRules')
      .mockImplementation((_payload, opts) => {
        capturedSignal = opts?.signal;
        return new Promise(() => {});
      });

    try {
      const { container, unmount } = render(
        <RegexRulesEditor
          rules={[
            { regex: '(?i)^/anime/(.*)$', replacement: '/a/$1' },
            { regex: '^/broken(', replacement: '/b/$1' },
            { regex: '(?i)^/anime/(.*)$', replacement: '/c/$1' },
          ]}
          onChange={vi.fn()}
        />
      );

      expect(screen.getByLabelText('正则表达式 1')).not.toHaveAttribute('aria-invalid');
      const brokenInput = screen.getByLabelText('正则表达式 2');
      const dupInput = screen.getByLabelText('正则表达式 3');
      expect(brokenInput).toHaveAttribute('aria-invalid', 'true');
      expect(dupInput).toHaveAttribute('aria-invalid', 'true');
      expect(screen.getByText('正则表达式语法无效')).toHaveAttribute('role', 'alert');
      expect(screen.getByText('存在重复的正则表达式')).toHaveAttribute('role', 'alert');

      // Empty sample path shows inline alert without calling API
      const sampleInput = screen.getByLabelText('测试路径');
      await user.clear(sampleInput);
      await user.keyboard('{Enter}');
      expect(previewSpy).not.toHaveBeenCalled();
      expect(sampleInput).toHaveAttribute('aria-invalid', 'true');
      expect(screen.getByText('请输入测试路径')).toBeInTheDocument();

      // Typing a valid path and pressing Enter triggers preview and attaches AbortSignal
      await user.type(sampleInput, '/anime/ep1.mkv{Enter}');
      expect(previewSpy).toHaveBeenCalledTimes(1);
      expect(capturedSignal?.aborted).toBe(false);

      const axeResults = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(axeResults.violations).toEqual([]);

      unmount();
      expect(capturedSignal?.aborted).toBe(true);
    } finally {
      previewSpy.mockRestore();
    }
  });
});
