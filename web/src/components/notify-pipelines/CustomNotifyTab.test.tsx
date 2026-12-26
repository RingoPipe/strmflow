import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { makeConfig } from '../../test/fixtures';
import { CustomNotifyTab } from './CustomNotifyTab';
import type { CustomNotifyConfig } from './types';

describe('CustomNotifyTab', () => {
  it('updates enable switch, name, URL, headers, body template, and hides body on GET', async () => {
    const user = userEvent.setup();
    let latest: CustomNotifyConfig = makeConfig().custom_notify;

    function Harness() {
      const [value, setValue] = useState<CustomNotifyConfig>(latest);
      latest = value;
      return <CustomNotifyTab value={value} onChange={setValue} />;
    }

    const { container } = render(<Harness />);

    await user.click(screen.getAllByRole('switch')[0]);
    await user.type(screen.getByLabelText('名称'), 'Bark Push');
    await user.type(screen.getByLabelText(/请求 URL/), 'https://api.day.app/push');
    await user.click(screen.getByRole('switch', { name: '增量变更' }));
    await user.click(screen.getByRole('switch', { name: '全量任务' }));
    await user.click(screen.getByRole('switch', { name: '异常告警' }));
    await user.click(screen.getByRole('switch', { name: 'Emby 入库' }));
    await user.click(screen.getByRole('switch', { name: '系统健康告警' }));

    // Add a header
    await user.click(screen.getByRole('button', { name: /添加请求头/ }));
    await user.type(screen.getByLabelText('Header 值 1'), 'Bearer abc');

    // POST mode shows Body template
    const bodyInput = screen.getByLabelText('Body 模板');
    await user.type(bodyInput, 'title={{{{title}}}}');

    expect(latest).toMatchObject({
      enabled: true,
      name: 'Bark Push',
      method: 'POST',
      url: 'https://api.day.app/push',
      notify_realtime_strm: false,
      notify_sync_task: false,
      notify_circuit_breaker: false,
      notify_emby_event: false,
      notify_system_health: false,
      headers: { 'X-Header-1': 'Bearer abc' },
    });
    expect(latest.body_template).toContain('title=');

    const axePost = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axePost.violations).toEqual([]);

    // Switch method to GET -> Body template hidden
    await user.selectOptions(screen.getByLabelText('请求方法'), 'GET');
    expect(latest.method).toBe('GET');
    expect(screen.queryByLabelText('Body 模板')).not.toBeInTheDocument();

    const axeGet = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeGet.violations).toEqual([]);
  });
});
