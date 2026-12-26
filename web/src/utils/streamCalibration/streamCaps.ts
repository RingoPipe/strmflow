function safePositiveCount(value: number): number {
  return Number.isFinite(value) ? Math.max(1, value) : 1;
}

function safeNonNegative(value: number): number {
  return Number.isFinite(value) ? Math.max(0, value) : 0;
}

// Tree-list streams (`files.list`)
export function recommendedTreeStreamCap(nAccounts: number, nProjects: number): number {
  const n = safePositiveCount(nAccounts);
  const p = safePositiveCount(nProjects);
  if (n <= 1) return 16;
  return Math.min(512, Math.min(p * 200, Math.max(16, n * 8)));
}

export function hardTreeStreamCap(nAccounts: number): number {
  return safePositiveCount(nAccounts) <= 1 ? 36 : 512;
}

// Metadata download streams (`alt=media`)
export function recommendedMetaDownloadStreamCap(nAccounts: number, nProjects: number): number {
  const n = safePositiveCount(nAccounts);
  const p = safePositiveCount(nProjects);
  if (n <= 1) return 24;
  return Math.min(256, Math.min(p * 128, Math.max(24, n * 8)));
}

export function hardMetaDownloadStreamCap(nAccounts: number): number {
  return safePositiveCount(nAccounts) <= 1 ? 48 : 320;
}

export function autoMetaDownloadStreams(
  nAccounts: number,
  nProjects: number,
  isLocalMount: boolean,
  capOverride = 0
): number {
  if (isLocalMount) return 4;
  const n = safePositiveCount(nAccounts);
  const hard = hardMetaDownloadStreamCap(n);
  const override = safeNonNegative(capOverride);
  const cap =
    override > 0
      ? Math.max(1, Math.min(override, hard))
      : recommendedMetaDownloadStreamCap(n, nProjects);
  const base = n <= 1 ? 16 : n <= 10 ? Math.min(48, n * 6) : Math.min(96, n * 4);
  return Math.max(1, Math.min(base, cap));
}

// Cloud write / mutation streams (upload / dedupe / FM batch write)
export function recommendedCloudWriteStreamCap(nWritable: number): number {
  const n = safePositiveCount(nWritable);
  if (n <= 1) return 6;
  return Math.min(12, 4 + n * 2);
}

export function hardCloudWriteStreamCap(nWritable: number): number {
  return safePositiveCount(nWritable) <= 1 ? 8 : 16;
}

export function autoCloudWriteStreams(nWritable: number, capOverride = 0): number {
  const n = safePositiveCount(nWritable);
  const hard = hardCloudWriteStreamCap(n);
  const override = safeNonNegative(capOverride);
  const cap =
    override > 0 ? Math.max(1, Math.min(override, hard)) : recommendedCloudWriteStreamCap(n);
  const base = n <= 1 ? 4 : n <= 3 ? 6 : 8;
  return Math.max(1, Math.min(base, cap));
}

export function formatPerAccountLoad(streams: number, nAccounts: number): string {
  const n = safePositiveCount(nAccounts);
  const ratio = safeNonNegative(streams) / n;
  return Number.isInteger(ratio) ? `${ratio} 流/号` : `${ratio.toFixed(1)} 流/号`;
}
