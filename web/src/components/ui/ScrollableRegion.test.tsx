import { createRef } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { ScrollableRegion } from './ScrollableRegion';

describe('ScrollableRegion', () => {
  it('renders a keyboard-focusable div region with ref forwarding and passes axe audit', async () => {
    const scrollRef = createRef<HTMLDivElement>();
    const { container } = render(
      <ScrollableRegion ref={scrollRef} label="重命名预览列表" className="max-h-72 overflow-y-auto">
        <div>项目 1</div>
        <div>项目 2</div>
      </ScrollableRegion>
    );

    const region = screen.getByRole('region', { name: '重命名预览列表' });
    expect(region.tagName).toBe('DIV');
    expect(region).toHaveAttribute('tabindex', '0');
    expect(region).toHaveClass(
      'focus-visible:outline-offset-[-2px]',
      'max-h-72',
      'overflow-y-auto'
    );
    expect(scrollRef.current).toBe(region);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports polymorphic pre and code elements with focus-visible outline offset', async () => {
    const preRef = createRef<HTMLPreElement>();
    const codeRef = createRef<HTMLElement>();
    const { container } = render(
      <div>
        <ScrollableRegion
          ref={preRef}
          as="pre"
          label="当前源码速览"
          className="overflow-auto font-mono"
        >
          {'<b>hello</b>'}
        </ScrollableRegion>
        <ScrollableRegion
          ref={codeRef}
          as="code"
          label="宿主机一键升级命令"
          className="block overflow-x-auto font-mono"
        >
          docker compose pull &amp;&amp; docker compose up -d
        </ScrollableRegion>
      </div>
    );

    const preRegion = screen.getByRole('region', { name: '当前源码速览' });
    expect(preRegion.tagName).toBe('PRE');
    expect(preRegion).toHaveAttribute('tabindex', '0');
    expect(preRegion).toHaveClass('focus-visible:outline-offset-[-2px]');
    expect(preRef.current).toBe(preRegion);

    const codeRegion = screen.getByRole('region', { name: '宿主机一键升级命令' });
    expect(codeRegion.tagName).toBe('CODE');
    expect(codeRegion).toHaveAttribute('tabindex', '0');
    expect(codeRegion).toHaveClass('focus-visible:outline-offset-[-2px]');
    expect(codeRef.current).toBe(codeRegion);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports role overrides including role="log" and role={undefined} and forwards native props', async () => {
    const onScroll = vi.fn();
    const { container } = render(
      <div>
        <ScrollableRegion
          role="log"
          aria-live="polite"
          aria-relevant="additions"
          label="实时运行日志"
          onScroll={onScroll}
          className="flex-1 min-h-[240px] overflow-y-auto"
        >
          <div>[INFO] started</div>
        </ScrollableRegion>
        <ScrollableRegion
          as="pre"
          role={undefined}
          label="版本更新代码块"
          className="overflow-x-auto"
        >
          <code>pnpm run build</code>
        </ScrollableRegion>
      </div>
    );

    const logRegion = screen.getByRole('log', { name: '实时运行日志' });
    expect(logRegion).toHaveAttribute('tabindex', '0');
    expect(logRegion).toHaveAttribute('aria-live', 'polite');
    expect(logRegion).toHaveAttribute('aria-relevant', 'additions');
    fireEvent.scroll(logRegion);
    expect(onScroll).toHaveBeenCalledTimes(1);

    const preEl = container.querySelector('pre');
    expect(preEl).not.toBeNull();
    expect(preEl).toHaveAttribute('tabindex', '0');
    expect(preEl).not.toHaveAttribute('role');
    expect(preEl).toHaveAttribute('aria-label', '版本更新代码块');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
