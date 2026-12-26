export const GCP_REQUIRED_APIS: {
  id: string;
  label: string;
  desc: string;
  optionalForOrg?: boolean;
}[] = [
  {
    id: 'cloudresourcemanager.googleapis.com',
    label: 'Cloud Resource Manager API',
    desc: '列举 / 新建 GCP 项目',
  },
  {
    id: 'iam.googleapis.com',
    label: 'IAM API',
    desc: '批量创建 / 删除 SA 及下载私钥',
  },
  {
    id: 'serviceusage.googleapis.com',
    label: 'Service Usage API',
    desc: '自动为新建子项目启用 Drive API',
  },
  {
    id: 'drive.googleapis.com',
    label: 'Google Drive API',
    desc: '共享盘授权与权限检测',
  },
  {
    id: 'cloudidentity.googleapis.com',
    label: 'Cloud Identity API',
    desc: '可选 · 域名组织群组自动拉人/清理',
    optionalForOrg: true,
  },
];

export function extractGcpProjectFromClientOrError(errorText = '', clientId = ''): string {
  const errMatch = errorText.match(/[?&]project=([a-zA-Z0-9_-]+)/);
  if (errMatch?.[1]) return errMatch[1];
  const cidMatch = clientId.trim().match(/^(\d+)-[a-zA-Z0-9_]+\.apps\.googleusercontent\.com/i);
  if (cidMatch?.[1]) return cidMatch[1];
  return '';
}

export function extractDisabledApiFromError(errorText = ''): string {
  const m = errorText.match(/\/apis\/api\/([a-z0-9.-]+)\//i);
  return m?.[1]?.toLowerCase() || '';
}

export function isGcpApiDisabledError(errorText = ''): boolean {
  const s = errorText.toLowerCase();
  return (
    s.includes('service_disabled') ||
    s.includes('尚未启用该 google cloud api') ||
    s.includes('console.developers.google.com/apis/api/') ||
    s.includes('has not been used in project')
  );
}

function hasDisallowedUrlChars(raw: string, trimmed: string): boolean {
  for (let i = 0; i < raw.length; i += 1) {
    const code = raw.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) {
      return true;
    }
  }
  return /\s/.test(trimmed);
}

export function toSafeHttpUrl(rawUrl?: string | null): string {
  const raw = rawUrl || '';
  const trimmed = raw.trim();
  if (!trimmed || hasDisallowedUrlChars(raw, trimmed) || /^https?:\/\/[/\\]/i.test(trimmed)) {
    return '';
  }
  try {
    const parsed = new URL(trimmed);
    if (
      (parsed.protocol === 'https:' || parsed.protocol === 'http:') &&
      parsed.hostname.length > 0 &&
      !parsed.username &&
      !parsed.password
    ) {
      return parsed.href;
    }
    return '';
  } catch {
    return '';
  }
}
