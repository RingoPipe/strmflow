import { expect, test } from './fixtures';

test.describe('Full-stack Workflows lifecycle and manual execution', () => {
  test('creates, edits, persists across reload, and executes a live workflow with run history in SQLite', async ({
    authenticatedPage: page,
    api,
  }) => {
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await expect(sidebar).toBeVisible({ timeout: 15_000 });
    await sidebar.locator('button', { hasText: '工作流编排' }).first().click();
    await expect(page.getByRole('heading', { level: 1, name: '工作流编排' })).toBeVisible();

    // Create a blank workflow via UI and capture the created workflow ID from the live backend.
    const createRespPromise = page.waitForResponse(
      (res) => res.url().endsWith('/api/workflows') && res.request().method() === 'POST'
    );
    await page.getByRole('button', { name: '新建空白画布' }).click();
    const createResp = await createRespPromise;
    expect(createResp.status()).toBe(200);
    const createdWorkflow = (await createResp.json()) as { id: string; name: string };
    expect(createdWorkflow.id).toBeTruthy();

    await expect(page.getByText('工作流列表 (1)')).toBeVisible();

    // Edit workflow name, select trigger node, and append a connected Merge node.
    const nameInput = page.getByLabel('工作流名称');
    await nameInput.fill('E2E Live Verification Flow');

    const canvas = page.getByRole('region', { name: '工作流画布' });
    const triggerNode = canvas.getByRole('button', { name: /节点：手动触发/ });
    await expect(triggerNode).toBeVisible();
    await triggerNode.click();
    await expect(triggerNode).toHaveAttribute('aria-pressed', 'true');

    await page.getByRole('button', { name: '添加节点' }).click();
    await page.getByRole('menuitem', { name: '多路汇合' }).click();
    await expect(canvas.getByRole('button', { name: /节点：多路汇合/ })).toBeVisible();
    await expect(page.getByText('未保存', { exact: true })).toBeVisible();

    // Save the edited workflow to SQLite.
    const saveRespPromise = page.waitForResponse(
      (res) =>
        res.url().includes(`/api/workflows/${createdWorkflow.id}`) &&
        res.request().method() === 'PUT'
    );
    await page.getByRole('button', { name: '保存', exact: true }).click();
    const saveResp = await saveRespPromise;
    expect(saveResp.status()).toBe(200);
    await expect(page.getByTestId('toast-status-region')).toContainText('工作流已保存');
    await expect(page.getByText('未保存', { exact: true })).toHaveCount(0);

    // Reload to verify the edited workflow and its connected nodes persisted in SQLite.
    await page.reload();
    await expect(sidebar).toBeVisible({ timeout: 15_000 });
    await sidebar.locator('button', { hasText: '工作流编排' }).first().click();
    await expect(page.getByRole('heading', { level: 1, name: '工作流编排' })).toBeVisible();
    await expect(page.getByLabel('工作流名称')).toHaveValue('E2E Live Verification Flow');
    await expect(canvas.getByRole('button', { name: /节点：手动触发/ })).toBeVisible();
    await expect(canvas.getByRole('button', { name: /节点：多路汇合/ })).toBeVisible();

    // Trigger a manual run against the live Rust workflow engine.
    const runRespPromise = page.waitForResponse(
      (res) =>
        res.url().includes(`/api/workflows/${createdWorkflow.id}/run`) &&
        res.request().method() === 'POST'
    );
    await page.getByRole('button', { name: '立即运行' }).click();
    const runResp = await runRespPromise;
    expect(runResp.status()).toBe(200);

    // Poll backend run history until the live execution completes and persists node runs.
    await expect
      .poll(
        async () => {
          const runsResp = await api.get(`/api/workflows/${createdWorkflow.id}/runs`);
          expect(runsResp.status()).toBe(200);
          const runs = (await runsResp.json()) as Array<{
            id: string;
            status: string;
            trigger_source: string;
            node_runs: Array<{ kind: string; status: string }>;
          }>;
          return runs[0]?.status ?? '';
        },
        { timeout: 15_000 }
      )
      .toBe('success');

    const finalRunsResp = await api.get(`/api/workflows/${createdWorkflow.id}/runs`);
    const finalRuns = (await finalRunsResp.json()) as Array<{
      id: string;
      workflow_id: string;
      workflow_name: string;
      trigger_source: string;
      status: string;
      summary: string;
      node_runs: Array<{ kind: string; status: string }>;
    }>;
    expect(finalRuns.length).toBeGreaterThanOrEqual(1);
    expect(finalRuns[0].workflow_id).toBe(createdWorkflow.id);
    expect(finalRuns[0].workflow_name).toBe('E2E Live Verification Flow');
    expect(finalRuns[0].status).toBe('success');
    expect(finalRuns[0].node_runs.map((n) => n.kind)).toEqual(
      expect.arrayContaining(['trigger_manual', 'merge'])
    );
    expect(finalRuns[0].node_runs.every((n) => n.status === 'success')).toBe(true);

    // Verify the UI runs tab reflects the completed execution record.
    await expect(page.getByRole('tab', { name: /运行记录 \(1\)/ })).toBeVisible({
      timeout: 15_000,
    });

    expect(pageErrors).toEqual([]);
  });
});
