import { expect, test } from './fixtures';

test.describe('Full-stack system self-update check and safe apply flow', () => {
  test('checks GitHub Releases stub, renders release notes, and safely rejects unsigned apply', async ({
    authenticatedPage: page,
    liveEnv,
  }) => {
    liveEnv.stub.setGitHubRelease({
      tagName: 'v9.9.9',
      htmlUrl: 'https://github.com/RingoPipe/strmflow/releases/tag/v9.9.9',
      publishedAt: '2026-12-20T00:00:00Z',
      body: '## v9.9.9 E2E Release\n- Verified live GitHub Releases stub integration\n- Preserves binary integrity during test apply',
      includeBinaryAsset: true,
      includeChecksums: false,
    });

    const sidebar = page.locator('aside nav[aria-label="主导航"]');
    await sidebar.locator('button', { hasText: '系统设置' }).first().click();
    await expect(page.getByRole('heading', { level: 1, name: '系统设置' })).toBeVisible();

    await page.getByRole('button', { name: '版本与系统更新' }).click();
    await expect(page.getByRole('button', { name: '立即检查更新' })).toBeVisible();

    const checkRespPromise = page.waitForResponse(
      (res) => res.url().includes('/api/system/update/check') && res.request().method() === 'POST'
    );
    await page.getByRole('button', { name: '立即检查更新' }).click();
    const checkResp = await checkRespPromise;
    expect(checkResp.status()).toBe(200);
    const checkSnap = (await checkResp.json()) as {
      can_self_update: boolean;
      latest?: { latest_version: string; has_update: boolean; release_notes: string };
    };
    expect(checkSnap.latest?.latest_version).toBe('v9.9.9');
    expect(checkSnap.latest?.has_update).toBe(true);

    await expect(page.getByText('发现新版本：v9.9.9')).toBeVisible();
    await expect(page.getByText('Verified live GitHub Releases stub integration')).toBeVisible();

    // Exercise apply safely: missing SHA256SUMS.txt causes backend to reject before touching binary.
    const applyBtn = page.getByRole('button', { name: /立即更新 \(v9\.9\.9\)/ });
    await expect(applyBtn).toBeVisible();
    const applyRespPromise = page.waitForResponse(
      (res) => res.url().includes('/api/system/update/apply') && res.request().method() === 'POST'
    );
    await applyBtn.click();
    const applyResp = await applyRespPromise;
    expect(applyResp.status()).toBe(400);
    const applyErr = (await applyResp.json()) as { error?: string };
    expect(applyErr.error).toContain('SHA256SUMS.txt');

    // Confirm backend process stayed healthy and untouched.
    const readyResp = await page.request.get(`${liveEnv.baseUrl}/readyz`);
    expect(readyResp.status()).toBe(200);
    expect(
      liveEnv.stub.requests.some(
        (r) => r.method === 'GET' && /\/repos\/[^/]+\/[^/]+\/releases\/latest$/.test(r.pathname)
      )
    ).toBe(true);
  });
});
