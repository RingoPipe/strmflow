export type SaPoolMode = 'none' | 'existing' | 'new';

export const DEFAULT_NEW_POOL_NAME = 'SA 并发只读池';

export const SA_TEXT_REQUIRED_ERROR = '请先选择 SA JSON 文件或粘贴 JSON 内容';

export const SA_JSON_PLACEHOLDER = `{
  "type": "service_account",
  "project_id": "my-gcp-project",
  "client_email": "sa-01@my-gcp-project.iam.gserviceaccount.com",
  "private_key": "-----BEGIN PRIVATE KEY-----\\n...\\n-----END PRIVATE KEY-----\\n"
}`;

interface ParsedSaFilesResult {
  jsonText: string;
  fileCount: number;
  recordCount: number;
}

interface BuildSaImportPayloadInput {
  saText: string;
  namePrefix: string;
  readOnlyLock: boolean;
  qpsLimit: string;
  poolMode: SaPoolMode;
  targetPoolId: string;
  newPoolName: string;
}

interface SaImportRequestPayload {
  sa_json_text: string;
  name_prefix: string;
  read_only_lock: boolean;
  qps_limit: number | null;
  pool_id: string;
  new_pool_name: string;
}

export async function parseSaJsonFiles(files: File[]): Promise<ParsedSaFilesResult> {
  const parsedObjs: unknown[] = [];
  for (const file of files) {
    const text = await file.text();
    const obj: unknown = JSON.parse(text);
    if (Array.isArray(obj)) {
      parsedObjs.push(...obj);
    } else {
      parsedObjs.push(obj);
    }
  }
  return {
    jsonText: JSON.stringify(parsedObjs, null, 2),
    fileCount: files.length,
    recordCount: parsedObjs.length,
  };
}

export function validateSaJsonText(saText: string): string | undefined {
  return !saText.trim() ? SA_TEXT_REQUIRED_ERROR : undefined;
}

export function buildSaImportPayload({
  saText,
  namePrefix,
  readOnlyLock,
  qpsLimit,
  poolMode,
  targetPoolId,
  newPoolName,
}: BuildSaImportPayloadInput): SaImportRequestPayload {
  const qpsNum = qpsLimit.trim() ? Number(qpsLimit.trim()) : null;
  return {
    sa_json_text: saText,
    name_prefix: namePrefix.trim(),
    read_only_lock: readOnlyLock,
    qps_limit: qpsNum !== null && Number.isFinite(qpsNum) && qpsNum > 0 ? qpsNum : null,
    pool_id: poolMode === 'existing' ? targetPoolId : '',
    new_pool_name: poolMode === 'new' ? newPoolName.trim() : '',
  };
}
