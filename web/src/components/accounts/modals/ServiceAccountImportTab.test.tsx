import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { installFetchRouter, jsonResponse, makePool } from '../../../test/fixtures';
import { getToasts } from '../../../stores/toastStore';
import { ServiceAccountImportTab } from './ServiceAccountImportTab';

function makeJsonFile(content: string, name: string): File {
  const file = new File([content], name, { type: 'application/json' });
  Object.defineProperty(file, 'text', {
    value: () => Promise.resolve(content),
  });
  return file;
}

function renderTab(overrides: Partial<React.ComponentProps<typeof ServiceAccountImportTab>> = {}) {
  const onImported = vi.fn().mockResolvedValue(undefined);

  const view = render(
    <ServiceAccountImportTab pools={[]} onImported={onImported} {...overrides} />
  );

  return { ...view, onImported };
}

describe('ServiceAccountImportTab', () => {
  it('renders defaults, validates empty JSON inline on submit, and disables existing pool mode without pools', async () => {
    const user = userEvent.setup();
    renderTab({ pools: [] });

    expect(screen.getByText('批量导入 Google Service Account (SA) JSON')).toBeInTheDocument();
    const submitBtn = screen.getByRole('button', { name: /校验私钥并批量导入/ });
    expect(submitBtn).toBeEnabled();

    await user.click(submitBtn);
    expect(screen.getByRole('alert')).toHaveTextContent('请先选择 SA JSON 文件或粘贴 JSON 内容');

    const radios = screen.getAllByRole('radio');
    expect(radios[0]).toBeChecked(); // new
    expect(radios[1]).toBeDisabled(); // existing
    expect(radios[2]).not.toBeDisabled(); // none

    const readOnlySwitch = screen.getByRole('switch');
    expect(readOnlySwitch).toHaveAttribute('aria-checked', 'true');
  });

  it('merges uploaded JSON files into textarea and reports invalid JSON files', async () => {
    const { container } = renderTab();
    const fileInput = container.querySelector('input[type="file"]') as HTMLInputElement;
    expect(fileInput).not.toBeNull();

    const file1 = makeJsonFile(
      JSON.stringify({ client_email: 'sa-1@proj.iam.gserviceaccount.com' }),
      'sa1.json'
    );
    const file2 = makeJsonFile(
      JSON.stringify([{ client_email: 'sa-2@proj.iam.gserviceaccount.com' }]),
      'sa2.json'
    );

    fireEvent.change(fileInput, { target: { files: [file1, file2] } });

    await waitFor(() => {
      expect(screen.getByText('已载入 2 个文件')).toBeInTheDocument();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已读取 2 个 SA JSON 文件，共 2 条记录' })
    );
    const textarea = screen.getByLabelText(/SA JSON 内容/, {
      selector: 'textarea',
    }) as HTMLTextAreaElement;
    expect(textarea.value).toContain('sa-1@proj.iam.gserviceaccount.com');
    expect(textarea.value).toContain('sa-2@proj.iam.gserviceaccount.com');

    // Invalid JSON file
    const brokenFile = makeJsonFile('{not-valid-json', 'broken.json');
    fireEvent.change(fileInput, { target: { files: [brokenFile] } });

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'error',
          text: expect.stringContaining('解析 JSON 文件失败'),
        })
      );
    });
  });

  it('submits import payload for new, existing, and none pool modes and clears state on success', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/accounts/import-sa': () => ({
        created: 2,
        updated: 1,
        account_ids: ['sa-1', 'sa-2'],
        pool_id: 'pool-existing',
      }),
    });
    const pool = makePool({ id: 'pool-existing', name: '已有只读池', account_ids: ['a1'] });
    const { onImported } = renderTab({ pools: [pool] });

    const textarea = screen.getByLabelText(/SA JSON 内容/, {
      selector: 'textarea',
    }) as HTMLTextAreaElement;
    fireEvent.change(textarea, {
      target: { value: '{"type":"service_account","client_email":"sa@p.iam.gserviceaccount.com"}' },
    });

    await user.type(screen.getByLabelText(/账号备注前缀/, { selector: 'input' }), '  media-sa  ');
    await user.type(screen.getByLabelText(/单号 QPS 上限/, { selector: 'input' }), '6.5');
    await user.click(screen.getByRole('switch'));
    expect(screen.getByRole('switch')).toHaveAttribute('aria-checked', 'false');

    // Switch to existing pool mode
    const radios = screen.getAllByRole('radio');
    await user.click(radios[1]);
    const poolSelect = screen.getByLabelText('选择目标号池') as HTMLSelectElement;
    expect(poolSelect.value).toBe('pool-existing');

    await user.click(screen.getByRole('button', { name: /校验私钥并批量导入/ }));

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0]).toMatchObject({
      method: 'POST',
      url: '/api/accounts/import-sa',
      body: {
        sa_json_text: '{"type":"service_account","client_email":"sa@p.iam.gserviceaccount.com"}',
        name_prefix: 'media-sa',
        read_only_lock: false,
        qps_limit: 6.5,
        pool_id: 'pool-existing',
        new_pool_name: '',
      },
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'success',
        text: '导入完成：新增 2 个，更新 1 个 Service Account',
      })
    );
    expect(onImported).toHaveBeenCalledTimes(1);
    expect(textarea.value).toBe('');

    // Submit in 'none' pool mode
    fireEvent.change(textarea, {
      target: {
        value: '{"type":"service_account","client_email":"sa2@p.iam.gserviceaccount.com"}',
      },
    });
    await user.click(radios[2]);
    await user.click(screen.getByRole('button', { name: /校验私钥并批量导入/ }));

    await waitFor(() => {
      expect(calls).toHaveLength(2);
    });
    expect(calls[1].body.pool_id).toBe('');
    expect(calls[1].body.new_pool_name).toBe('');
  });

  it('reports API errors and preserves textarea content for retry', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'POST /api/accounts/import-sa': () => jsonResponse({ error: 'invalid PEM private key' }, 400),
    });
    const { onImported } = renderTab();

    const textarea = screen.getByLabelText(/SA JSON 内容/, {
      selector: 'textarea',
    }) as HTMLTextAreaElement;
    fireEvent.change(textarea, { target: { value: '{"type":"service_account"}' } });
    await user.click(screen.getByRole('button', { name: /校验私钥并批量导入/ }));

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'error',
          text: expect.stringContaining('invalid PEM private key'),
        })
      );
    });
    expect(onImported).not.toHaveBeenCalled();
    expect(textarea.value).toBe('{"type":"service_account"}');
  });

  it('allows switching between all pool target modes, editing new pool name, and choosing among multiple existing pools', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/accounts/import-sa': () => ({
        created: 1,
        updated: 0,
        account_ids: ['sa-9'],
        pool_id: 'pool-b',
      }),
    });
    const poolA = makePool({ id: 'pool-a', name: '号池 A', account_ids: ['a1'] });
    const poolB = makePool({ id: 'pool-b', name: '号池 B', account_ids: ['b1', 'b2'] });
    renderTab({ pools: [poolA, poolB] });

    const radios = screen.getAllByRole('radio');
    const newPoolInput = screen.getByLabelText('新号池名称');
    await user.clear(newPoolInput);
    await user.type(newPoolInput, '自定义 SA 号池');
    expect(newPoolInput).toHaveValue('自定义 SA 号池');

    await user.click(radios[1]);
    await user.selectOptions(screen.getByLabelText('选择目标号池'), 'pool-b');
    expect(screen.getByLabelText('选择目标号池')).toHaveValue('pool-b');

    await user.click(radios[0]);
    expect(screen.getByLabelText('新号池名称')).toHaveValue('自定义 SA 号池');

    const textarea = screen.getByLabelText(/SA JSON 内容/, {
      selector: 'textarea',
    }) as HTMLTextAreaElement;
    fireEvent.change(textarea, {
      target: {
        value: '{"type":"service_account","client_email":"sa9@p.iam.gserviceaccount.com"}',
      },
    });
    await user.click(screen.getByRole('button', { name: /校验私钥并批量导入/ }));

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0].body).toMatchObject({
      pool_id: '',
      new_pool_name: '自定义 SA 号池',
    });
  });

  it('auto-selects first pool when pools arrive after mount, keeps file input keyboard-accessible, and passes axe-core', async () => {
    const user = userEvent.setup();
    const onImported = vi.fn().mockResolvedValue(undefined);
    const { container, rerender } = render(
      <ServiceAccountImportTab pools={[]} onImported={onImported} />
    );

    const fileInput = container.querySelector('input[type="file"]') as HTMLInputElement;
    expect(fileInput).toHaveClass('sr-only');
    expect(fileInput).not.toHaveClass('hidden');

    const latePool = makePool({ id: 'pool-late', name: '延迟加载号池', account_ids: [] });
    rerender(<ServiceAccountImportTab pools={[latePool]} onImported={onImported} />);

    const radios = screen.getAllByRole('radio');
    await user.click(radios[1]);
    expect(screen.getByLabelText('选择目标号池')).toHaveValue('pool-late');

    const file = makeJsonFile(
      JSON.stringify({ client_email: 'sa-late@proj.iam.gserviceaccount.com' }),
      'late.json'
    );
    fireEvent.change(fileInput, { target: { files: [file] } });

    const statusBadge = await screen.findByRole('status');
    expect(statusBadge).toHaveAttribute('aria-live', 'polite');
    expect(statusBadge).toHaveTextContent('已载入 1 个文件');

    expect(
      (await axe.run(container, { rules: { 'color-contrast': { enabled: false } } })).violations
    ).toEqual([]);
  });
});
