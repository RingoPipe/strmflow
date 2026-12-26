import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { ActivityPulseStrip } from './ActivityPulseStrip';
import { CapsuleBar } from './CapsuleBar';
import { DeliveryDotMatrix } from './DeliveryDotMatrix';
import { MicroSparkline } from './MicroSparkline';
import { FormattedPath } from './PrecisionPrimitives';
import { RingGauge } from './RingGauge';
import { SegmentedControl } from './SegmentedControl';

describe('Micro visual & control primitives edge cases', () => {
  it('clamps RingGauge boundary values (0, 100, negative, over-100, NaN, Infinity) and toggles decorative/labeled semantics', async () => {
    const { container } = render(
      <div>
        <RingGauge percent={0} size={24} strokeWidth={3} tone="good" title="空进度" />
        <RingGauge percent={100} size={24} strokeWidth={3} tone="warn" title="满进度" />
        <RingGauge percent={-40} tone="bad" title="负值钳制" />
        <RingGauge percent={160} tone="neutral" title="超限钳制" />
        <RingGauge percent={Number.NaN} />
        <RingGauge percent={Number.POSITIVE_INFINITY} />
      </div>
    );

    const zeroSvg = screen.getByRole('img', { name: '空进度' });
    const fullSvg = screen.getByRole('img', { name: '满进度' });
    const negSvg = screen.getByRole('img', { name: '负值钳制' });
    const overSvg = screen.getByRole('img', { name: '超限钳制' });

    const zeroCircles = zeroSvg.querySelectorAll('circle');
    const fullCircles = fullSvg.querySelectorAll('circle');
    expect(Number(zeroCircles[1].getAttribute('stroke-dashoffset'))).toBeCloseTo(
      Number(zeroCircles[1].getAttribute('stroke-dasharray')),
      5
    );
    expect(Number(fullCircles[1].getAttribute('stroke-dashoffset'))).toBeCloseTo(0, 5);

    const negCircles = negSvg.querySelectorAll('circle');
    const overCircles = overSvg.querySelectorAll('circle');
    expect(Number(negCircles[1].getAttribute('stroke-dashoffset'))).toBeCloseTo(
      Number(negCircles[1].getAttribute('stroke-dasharray')),
      5
    );
    expect(Number(overCircles[1].getAttribute('stroke-dashoffset'))).toBeCloseTo(0, 5);

    const decorativeSvgs = container.querySelectorAll('svg[aria-hidden="true"]');
    expect(decorativeSvgs).toHaveLength(2);
    for (const svg of decorativeSvgs) {
      expect(svg).not.toHaveAttribute('role');
      expect(svg.querySelector('title')).toBeNull();
    }

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('handles CapsuleBar empty, zero/negative/NaN, clamped widths, and decorative vs labeled states', async () => {
    const { container } = render(
      <div>
        <CapsuleBar
          title="边界分布"
          className="w-32"
          segments={[
            { key: 'tiny', percent: 1, tone: 'good' },
            { key: 'huge', percent: 150, tone: 'bad' },
            { key: 'zero', percent: 0, tone: 'warn' },
            { key: 'neg', percent: -10, tone: 'neutral' },
            { key: 'nan', percent: Number.NaN, tone: 'good' },
          ]}
        />
        <CapsuleBar segments={[]} />
      </div>
    );

    const labeled = screen.getByRole('img', { name: '边界分布' });
    expect(labeled).toHaveClass('w-32');
    expect(labeled).not.toHaveAttribute('aria-hidden');
    expect(labeled.children).toHaveLength(2);
    expect((labeled.children[0] as HTMLElement).style.width).toBe('4%');
    expect((labeled.children[1] as HTMLElement).style.width).toBe('100%');

    const decorative = container.querySelector('span[aria-hidden="true"]') as HTMLElement;
    expect(decorative).not.toBeNull();
    expect(decorative).not.toHaveAttribute('role');
    expect(decorative.children).toHaveLength(0);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders SegmentedControl default sm size, zero/omitted badges, empty options, and keyboard interactions', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();

    const { container } = render(
      <div>
        <SegmentedControl
          ariaLabel="状态筛选"
          value="all"
          onChange={onChange}
          className="ml-2"
          options={[
            { value: 'all', label: '全部', badge: 0 },
            { value: 'running', label: '运行中' },
            { value: 'failed', label: '失败', badge: '9+' },
          ]}
        />
        <SegmentedControl ariaLabel="空选项" value="none" onChange={onChange} options={[]} />
      </div>
    );

    const group = screen.getByRole('group', { name: '状态筛选' });
    expect(group).toHaveClass('ml-2');

    const allBtn = screen.getByRole('button', { name: /全部/ });
    const runningBtn = screen.getByRole('button', { name: '运行中' });
    const failedBtn = screen.getByRole('button', { name: /失败/ });

    expect(allBtn).toHaveClass('px-2.5', 'text-xs');
    expect(allBtn).toHaveAttribute('aria-pressed', 'true');
    expect(allBtn).toHaveTextContent('0');
    expect(runningBtn).toHaveAttribute('aria-pressed', 'false');
    expect(failedBtn).toHaveTextContent('9+');

    runningBtn.focus();
    await user.keyboard('{Enter}');
    expect(onChange).toHaveBeenCalledWith('running');

    failedBtn.focus();
    await user.keyboard(' ');
    expect(onChange).toHaveBeenCalledWith('failed');

    const emptyGroup = screen.getByRole('group', { name: '空选项' });
    expect(emptyGroup.children).toHaveLength(0);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('handles ActivityPulseStrip empty buckets, zero-count errors, negative/NaN counts, and height clamping', async () => {
    const { container } = render(
      <div>
        <ActivityPulseStrip buckets={[]} label="空周期" />
        <ActivityPulseStrip
          buckets={[
            { count: -5 },
            { count: Number.NaN },
            { count: 0, hasError: true },
            { count: 10, hasError: true },
            { count: 10 },
          ]}
          label="异常周期"
        />
      </div>
    );

    const emptyStrip = screen.getByRole('img', { name: '空周期：共 0 个时段，活跃 0，异常 0' });
    expect(emptyStrip.children).toHaveLength(0);

    const strip = screen.getByRole('img', { name: '异常周期：共 5 个时段，活跃 3，异常 2' });
    const items = Array.from(strip.children) as HTMLElement[];
    expect(items.map((el) => el.getAttribute('data-bucket-state'))).toEqual([
      'empty',
      'empty',
      'error',
      'error',
      'active',
    ]);

    const emptyBar = items[0].lastElementChild as HTMLElement;
    const zeroErrorBar = items[2].lastElementChild as HTMLElement;
    const maxErrorBar = items[3].lastElementChild as HTMLElement;
    const maxActiveBar = items[4].lastElementChild as HTMLElement;

    expect(emptyBar.style.height).toBe('18%');
    expect(zeroErrorBar.style.height).toBe('25%');
    expect(maxErrorBar.style.height).toBe('75%');
    expect(maxActiveBar.style.height).toBe('100%');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders MicroSparkline standby fallback for short/inactive/non-finite series and valid SVG path for active series', async () => {
    const { container } = render(
      <div>
        <MicroSparkline values={[4, 4, 4]} label="平稳曲线" />
        <MicroSparkline values={[-10, 0, 10]} />
        <MicroSparkline values={[Number.NaN, Number.POSITIVE_INFINITY, 2]} label="脏数据回退" />
        <MicroSparkline values={[1, 2, 3]} active={false} label="暂停状态" />
      </div>
    );

    const flatSvg = screen.getByRole('img', { name: '平稳曲线' });
    expect(flatSvg.querySelector('path')).not.toBeNull();
    expect(flatSvg.querySelector('circle')).not.toBeNull();
    expect(flatSvg.querySelector('path')?.getAttribute('d')).not.toContain('NaN');

    const dirtySvg = screen.getByRole('img', { name: '脏数据回退' });
    expect(dirtySvg.querySelector('line')).not.toBeNull();
    expect(dirtySvg.querySelector('path')).toBeNull();

    const pausedSvg = screen.getByRole('img', { name: '暂停状态' });
    expect(pausedSvg.querySelector('line')).not.toBeNull();

    const decorativeSvg = container.querySelector('svg[aria-hidden="true"]') as SVGSVGElement;
    expect(decorativeSvg).not.toBeNull();
    expect(decorativeSvg).not.toHaveAttribute('role');
    expect(decorativeSvg.querySelector('path')).not.toBeNull();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders DeliveryDotMatrix for empty and homogeneous state arrays with accurate ARIA summary', async () => {
    const { container } = render(
      <div>
        <DeliveryDotMatrix states={[]} label="空投递" />
        <DeliveryDotMatrix states={['ok', 'ok']} />
        <DeliveryDotMatrix states={['fail', 'idle', 'idle']} label="部分异常" />
      </div>
    );

    const emptyMatrix = screen.getByRole('img', { name: '空投递：正常 0，异常 0，空闲 0' });
    expect(emptyMatrix.children).toHaveLength(0);

    const okMatrix = screen.getByRole('img', { name: '投递状态：正常 2，异常 0，空闲 0' });
    expect(okMatrix.querySelectorAll('[data-state="ok"]')).toHaveLength(2);

    const partialMatrix = screen.getByRole('img', { name: '部分异常：正常 0，异常 1，空闲 2' });
    expect(partialMatrix.querySelectorAll('[data-state="fail"]')).toHaveLength(1);
    expect(partialMatrix.querySelectorAll('[data-state="idle"]')).toHaveLength(2);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('splits long FormattedPath leaf filenames with preserved tail and supports backslash separators', () => {
    const { container } = render(
      <div>
        <FormattedPath path="/Media/Anime/VeryLongSeriesTitleWithManyCharacters_S01E12_1080p_REMUX.mkv" />
        <FormattedPath path="D:\\Media\\Movie\\Film.strm" />
      </div>
    );

    const tails = container.querySelectorAll('[data-path-tail]');
    expect(tails).toHaveLength(2);
    expect(tails[0].textContent).toContain('.mkv');
    expect(tails[1].textContent).toBe('Film.strm');
  });
});
