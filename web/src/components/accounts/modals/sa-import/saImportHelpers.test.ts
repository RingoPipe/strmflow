import { describe, expect, it } from 'vitest';
import {
  buildSaImportPayload,
  parseSaJsonFiles,
  SA_TEXT_REQUIRED_ERROR,
  validateSaJsonText,
} from './saImportHelpers';

function makeJsonFile(content: string, name: string): File {
  const file = new File([content], name, { type: 'application/json' });
  Object.defineProperty(file, 'text', {
    value: () => Promise.resolve(content),
  });
  return file;
}

describe('saImportHelpers', () => {
  it('merges single objects and arrays across multiple JSON files', async () => {
    const file1 = makeJsonFile(JSON.stringify({ client_email: 'a@example.com' }), 'a.json');
    const file2 = makeJsonFile(
      JSON.stringify([{ client_email: 'b@example.com' }, { client_email: 'c@example.com' }]),
      'b.json'
    );

    const result = await parseSaJsonFiles([file1, file2]);
    expect(result.fileCount).toBe(2);
    expect(result.recordCount).toBe(3);
    expect(JSON.parse(result.jsonText)).toEqual([
      { client_email: 'a@example.com' },
      { client_email: 'b@example.com' },
      { client_email: 'c@example.com' },
    ]);
  });

  it('rejects malformed JSON files', async () => {
    const broken = makeJsonFile('{invalid', 'broken.json');
    await expect(parseSaJsonFiles([broken])).rejects.toThrow();
  });

  it('validates non-empty SA JSON text', () => {
    expect(validateSaJsonText('')).toBe(SA_TEXT_REQUIRED_ERROR);
    expect(validateSaJsonText('   \n\t  ')).toBe(SA_TEXT_REQUIRED_ERROR);
    expect(validateSaJsonText('{"type":"service_account"}')).toBeUndefined();
  });

  it('builds import payloads for new, existing, and none pool modes and normalizes QPS', () => {
    expect(
      buildSaImportPayload({
        saText: '{}',
        namePrefix: '  prefix  ',
        readOnlyLock: true,
        qpsLimit: ' 4.5 ',
        poolMode: 'new',
        targetPoolId: 'pool-1',
        newPoolName: '  My Pool  ',
      })
    ).toEqual({
      sa_json_text: '{}',
      name_prefix: 'prefix',
      read_only_lock: true,
      qps_limit: 4.5,
      pool_id: '',
      new_pool_name: 'My Pool',
    });

    expect(
      buildSaImportPayload({
        saText: '{}',
        namePrefix: '',
        readOnlyLock: false,
        qpsLimit: '0',
        poolMode: 'existing',
        targetPoolId: 'pool-2',
        newPoolName: 'Ignored',
      })
    ).toEqual({
      sa_json_text: '{}',
      name_prefix: '',
      read_only_lock: false,
      qps_limit: null,
      pool_id: 'pool-2',
      new_pool_name: '',
    });

    expect(
      buildSaImportPayload({
        saText: '{}',
        namePrefix: '',
        readOnlyLock: true,
        qpsLimit: '',
        poolMode: 'none',
        targetPoolId: 'pool-2',
        newPoolName: 'Ignored',
      })
    ).toEqual({
      sa_json_text: '{}',
      name_prefix: '',
      read_only_lock: true,
      qps_limit: null,
      pool_id: '',
      new_pool_name: '',
    });

    for (const badQps of ['Infinity', '-Infinity', 'NaN', '-5']) {
      expect(
        buildSaImportPayload({
          saText: '{}',
          namePrefix: '',
          readOnlyLock: true,
          qpsLimit: badQps,
          poolMode: 'none',
          targetPoolId: '',
          newPoolName: '',
        }).qps_limit
      ).toBeNull();
    }
  });
});
