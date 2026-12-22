import { expect, test } from '@playwright/test';
import { fulfillJson, installMockApi } from './fixtures';

test.describe('Notify & Webhook panel E2E flows', () => {
  test('configures Telegram, switches WeChat/Custom modes with error handling, and performs Outbound Webhook CRUD', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    await installMockApi(page, {
      customHandler: async (route, method, pathname) => {
        if (pathname === '/api/test/notify' && method === 'POST') {
          const body = route.request().postDataJSON() as { channel: string };
          if (body.channel === 'wechat') {
            await fulfillJson(route, { error: '无效的 Webhook Key' }, 400);
            return true;
          }
          await fulfillJson(route, { message: 'Telegram 测试消息已送达' });
          return true;
        }
        if (pathname === '/api/test/outbound-webhook' && method === 'POST') {
          await fulfillJson(route, { results: ['200 OK (12ms)'] });
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await sidebar.getByRole('button', { name: '消息与 Webhook' }).click();
    await expect(page.getByRole('heading', { level: 1, name: '消息与 Webhook' })).toBeVisible();

    // Edit Telegram settings, test send, and save
    const saveBtn = page.getByRole('button', { name: /保存配置/ }).first();
    await expect(saveBtn).toBeDisabled();
    await page.getByRole('textbox', { name: /Chat ID/ }).fill('-100123456789');
    await page.getByRole('switch', { name: '增量变更' }).click();
    await expect(saveBtn).toBeEnabled();

    await page.getByRole('button', { name: /测试发送/ }).click();
    await expect(page.getByTestId('toast-status-region')).toContainText('Telegram 测试消息已送达');

    await saveBtn.click();
    await expect(page.getByTestId('toast-status-region')).toContainText('通知配置已保存');
    await expect(saveBtn).toBeDisabled();

    // Switch to WeChat tab, verify webhook_bot mode and failing test notification toast
    await page.getByRole('tab', { name: '企业微信' }).click();
    await page.getByLabel('接入模式').selectOption('webhook_bot');
    await page.getByRole('button', { name: /测试发送/ }).click();
    await expect(page.getByTestId('toast-alert-region')).toContainText('无效的 Webhook Key');

    // Switch to Custom Notify tab and verify GET hides Body template
    await page.getByRole('tab', { name: '自定义推送' }).click();
    await expect(page.getByRole('textbox', { name: 'Body 模板' })).toBeVisible();
    await page.getByLabel('请求方法').selectOption('GET');
    await expect(page.getByRole('textbox', { name: 'Body 模板' })).toHaveCount(0);
    // Reset dirty custom notify change before moving on
    const unsavedBar = page.getByRole('region', { name: '未保存修改操作栏' });
    await unsavedBar.getByRole('button', { name: '放弃修改' }).click();

    // Switch to Outbound Webhooks tab: add, simulate test, save, toggle, and delete
    await page.getByRole('tab', { name: /下游业务 Webhook/ }).click();
    await expect(page.getByText('暂无下游 Webhook')).toBeVisible();

    await page.getByRole('button', { name: /添加 Webhook/ }).click();
    const whDialog = page.getByRole('dialog', { name: '添加下游 Webhook' });
    await expect(whDialog).toBeVisible();
    const nameInput = whDialog.getByLabel(/名称/);
    await nameInput.fill('Media Hook');
    await whDialog.getByLabel('报文格式').selectOption('custom_template');
    await whDialog.getByRole('button', { name: '{{TASK_NAME}}' }).click();
    await expect(whDialog.getByLabel('Body 模板')).toHaveValue(/\{\{TASK_NAME\}\}/);

    await whDialog.getByRole('button', { name: '发送' }).click();
    await expect(page.getByTestId('toast-status-region')).toContainText('200 OK (12ms)');

    await whDialog.getByRole('button', { name: '保存' }).click();
    await expect(page.getByTestId('toast-status-region')).toContainText('下游 Webhook 已保存');
    await expect(page.getByText('Media Hook')).toBeVisible();

    const whToggle = page.getByRole('switch', { name: '启用 Webhook Media Hook' });
    await expect(whToggle).toHaveAttribute('aria-checked', 'true');
    await whToggle.click();
    await expect(whToggle).toHaveAttribute('aria-checked', 'false');

    await page.getByRole('button', { name: '删除 Webhook Media Hook' }).click();
    const delDialog = page.getByRole('dialog');
    await expect(delDialog).toContainText('删除下游 Webhook「Media Hook」？');
    await delDialog.getByRole('button', { name: '确认删除' }).click();
    await expect(page.getByText('暂无下游 Webhook')).toBeVisible();

    expect(pageErrors).toEqual([]);
  });
});

test.describe('System settings panel E2E flows', () => {
  test('edits auth/webhook/defaults sections, guards destructive log cleanup, and surfaces validation and save API errors', async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    let failConfigSave = false;

    await installMockApi(page, {
      customHandler: async (route, method, pathname) => {
        if (pathname === '/api/config' && method === 'PUT' && failConfigSave) {
          await fulfillJson(route, { error: '写入配置文件权限不足' }, 500);
          return true;
        }
        if (pathname === '/api/logs/clear-files' && method === 'POST') {
          await fulfillJson(route, { removed_files: 6 });
          return true;
        }
        return false;
      },
    });

    await page.goto('/');
    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await sidebar.getByRole('button', { name: '系统设置' }).click();
    await expect(page.getByRole('heading', { level: 1, name: '系统设置' })).toBeVisible();

    const saveBtn = page.getByRole('button', { name: /保存当前设置/ }).first();
    await expect(saveBtn).toBeDisabled();

    // Toggle domain restriction and regenerate API token, then save
    const switches = page.getByRole('switch');
    await switches.nth(1).click();
    await page.getByRole('button', { name: '重新生成' }).click();
    await expect(saveBtn).toBeEnabled();
    await expect(page.getByRole('region', { name: '未保存修改操作栏' })).toBeVisible();

    await saveBtn.click();
    await expect(page.getByTestId('toast-status-region')).toContainText('系统设置已保存');
    await expect(saveBtn).toBeDisabled();

    // Switch to Google Push section and verify live computed callback URL
    const sectionNav = page.locator('nav[aria-label="系统设置分组"]');
    await sectionNav.getByRole('button', { name: /Google Push 监听/ }).click();
    await page
      .getByRole('textbox', { name: '公网 HTTPS 域名' })
      .fill('https://media.example.org///');
    await page.getByRole('textbox', { name: '接收路径' }).fill('///hooks/gd');
    await expect(page.getByRole('textbox', { name: '完整回调 URL' })).toHaveValue(
      'https://media.example.org/hooks/gd'
    );

    // Switch to default sync rules section and save via unsaved bar
    await sectionNav.getByRole('button', { name: /默认同步规则/ }).click();
    await page.getByLabel('默认直链协议').selectOption('alist');
    await page
      .getByRole('region', { name: '未保存修改操作栏' })
      .getByRole('button', { name: /保存当前设置/ })
      .click();
    await expect(page.getByTestId('toast-status-region')).toContainText('系统设置已保存');

    // Switch to logging policy section and test cancel + confirm log cleanup
    await sectionNav.getByRole('button', { name: /日志文件策略/ }).click();
    const clearBtn = page.getByRole('button', { name: /立即清理日志文件/ });
    await clearBtn.click();
    const cancelDialog = page.getByRole('dialog');
    await expect(cancelDialog).toContainText('确认删除日志目录下的全部历史日志文件？');
    await cancelDialog.getByRole('button', { name: '取消' }).click();
    await expect(cancelDialog).toHaveCount(0);

    await clearBtn.click();
    await page.getByRole('dialog').getByRole('button', { name: '确认删除' }).click();
    await expect(page.getByTestId('toast-status-region')).toContainText('已删除 6 个日志文件');

    // Return to auth section: verify validation error on empty username & 500 save error preserving dirty state
    await sectionNav.getByRole('button', { name: /常规与访问鉴权/ }).click();
    const adminInput = page.getByLabel('管理员账号');
    await adminInput.fill('');
    await page
      .getByRole('region', { name: '未保存修改操作栏' })
      .getByRole('button', { name: /保存当前设置/ })
      .click();
    await expect(page.getByTestId('toast-alert-region')).toContainText('管理员账号不能为空');

    failConfigSave = true;
    await adminInput.fill('ops_admin');
    await page
      .getByRole('region', { name: '未保存修改操作栏' })
      .getByRole('button', { name: /保存当前设置/ })
      .click();
    await expect(page.getByTestId('toast-alert-region')).toContainText('写入配置文件权限不足');
    await expect(page.getByRole('region', { name: '未保存修改操作栏' })).toBeVisible();

    expect(pageErrors).toEqual([]);
  });
});
