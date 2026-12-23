import { describe, expect, it } from 'vitest';
import { WEBHOOK_FORMAT_OPTIONS, WEBHOOK_TEST_ACTION_OPTIONS, getSecretFieldCopy } from './types';

describe('outbound-webhook-modal types helpers', () => {
  it('exposes expected format and test action options', () => {
    expect(WEBHOOK_FORMAT_OPTIONS.map((o) => o.value)).toEqual([
      'native_json',
      'clouddrive2_compat',
      'custom_template',
    ]);
    expect(WEBHOOK_TEST_ACTION_OPTIONS.map((o) => o.value)).toEqual(['create', 'delete']);
  });

  it('computes secret field copy for create, edit, and clear_secret states', () => {
    expect(getSecretFieldCopy(false, false)).toEqual({
      tip: '可选，填写后发送请求将附带 HMAC 签名',
      placeholder: '可选，用于 HMAC 签名',
      clearButtonLabel: '清除密钥',
    });

    expect(getSecretFieldCopy(true, false)).toEqual({
      tip: '已保存的密钥不会回显，留空保存将保留原值；如需关闭 HMAC 签名请点击右侧清除按钮',
      placeholder: '留空保持不变',
      clearButtonLabel: '清除密钥',
    });

    expect(getSecretFieldCopy(true, true)).toEqual({
      tip: '已保存的密钥不会回显，留空保存将保留原值；如需关闭 HMAC 签名请点击右侧清除按钮',
      placeholder: '保存后将清除密钥并关闭 HMAC 签名',
      clearButtonLabel: '取消清除',
    });
  });
});
