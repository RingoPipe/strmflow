import { useState } from 'react';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { PathRule, RegexMappingRule } from '../../types/common';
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
});
