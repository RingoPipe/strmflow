import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// Conservative per-file floors calibrated against dev baseline minimums
// (lowest on dev: 70.93% lines/statements, 55.00% branches, 18.18% functions).
// Ratchet these floors upward in this single block as legacy gaps close.
export const PER_FILE_THRESHOLDS = {
  lines: 70,
  branches: 55,
  functions: 15,
  statements: 70,
};

export const METRICS = /** @type {const} */ (['lines', 'branches', 'functions', 'statements']);

function normalizeRelPath(webRoot, filePath) {
  const relPath = path.relative(webRoot, filePath);
  return relPath.split(path.sep).join('/').replace(/\\/g, '/');
}

function validateThresholds(thresholds) {
  if (!thresholds || typeof thresholds !== 'object' || Array.isArray(thresholds)) {
    return 'Invalid thresholds configuration';
  }
  for (const metricName of METRICS) {
    const floor = thresholds[metricName];
    if (typeof floor !== 'number' || !Number.isFinite(floor) || floor < 0 || floor > 100) {
      return `Invalid threshold for ${metricName}: ${String(floor)}`;
    }
  }
  return null;
}

export function evaluateCoverageSummary(summary, webRoot, thresholds = PER_FILE_THRESHOLDS) {
  const thresholdError = validateThresholds(thresholds);
  if (thresholdError) {
    return {
      ok: false,
      error: thresholdError,
      fileCount: 0,
      violations: [],
    };
  }

  if (!summary || typeof summary !== 'object' || Array.isArray(summary)) {
    return {
      ok: false,
      error: 'Invalid coverage summary structure',
      fileCount: 0,
      violations: [],
    };
  }

  const fileEntries = Object.entries(summary)
    .filter(([key]) => key !== 'total')
    .sort(([a], [b]) => a.localeCompare(b));

  if (fileEntries.length === 0) {
    return {
      ok: false,
      error: 'Coverage summary contains no source files',
      fileCount: 0,
      violations: [],
    };
  }

  const violations = [];

  for (const [filePath, metrics] of fileEntries) {
    const relPath = normalizeRelPath(webRoot, filePath);
    if (!metrics || typeof metrics !== 'object' || Array.isArray(metrics)) {
      violations.push({ relPath, failedMetrics: ['invalid metrics object'] });
      continue;
    }

    const failedMetrics = [];

    for (const metricName of METRICS) {
      const metric = metrics[metricName];
      if (!metric || typeof metric !== 'object' || Array.isArray(metric)) {
        failedMetrics.push(`${metricName}: missing metric`);
        continue;
      }
      if (typeof metric.total !== 'number' || !Number.isFinite(metric.total) || metric.total < 0) {
        failedMetrics.push(`${metricName}: invalid total (${String(metric.total)})`);
        continue;
      }
      // Skip metrics with zero measurable items (e.g. files without branches or functions).
      if (metric.total === 0) continue;
      const floor = thresholds[metricName];
      if (
        typeof metric.pct !== 'number' ||
        !Number.isFinite(metric.pct) ||
        metric.pct < 0 ||
        metric.pct > 100
      ) {
        failedMetrics.push(`${metricName}: ${String(metric.pct)}% < ${floor}%`);
        continue;
      }
      if (metric.pct < floor) {
        failedMetrics.push(`${metricName}: ${metric.pct.toFixed(2)}% < ${floor}%`);
      }
    }

    if (failedMetrics.length > 0) {
      violations.push({ relPath, failedMetrics });
    }
  }

  return {
    ok: violations.length === 0,
    error: null,
    fileCount: fileEntries.length,
    violations,
  };
}

export function runCoverageCheck(argv = process.argv.slice(2), options = {}) {
  const scriptDir = path.dirname(fileURLToPath(import.meta.url));
  const webRoot = options.webRoot ?? path.resolve(scriptDir, '..');
  const cwd = options.cwd ?? process.cwd();
  const thresholds = options.thresholds ?? PER_FILE_THRESHOLDS;
  const log = options.log ?? console.log;
  const errorLog = options.errorLog ?? console.error;

  const args = Array.isArray(argv) ? argv : [];
  if (args.includes('--help') || args.includes('-h')) {
    log('Usage: node scripts/check-per-file-coverage.mjs [coverage-summary.json]');
    return 0;
  }

  const unknownFlag = args.find((arg) => typeof arg === 'string' && arg.startsWith('-'));
  if (unknownFlag) {
    errorLog(`[FAIL] Unknown option: ${unknownFlag}`);
    return 2;
  }

  if (args.length > 1) {
    errorLog(`[FAIL] Expected at most one coverage summary path argument, got ${args.length}`);
    return 2;
  }

  if (args.length === 1 && (typeof args[0] !== 'string' || args[0].trim() === '')) {
    errorLog('[FAIL] Coverage summary path argument must be a non-empty string');
    return 2;
  }

  const summaryPath = args[0]
    ? path.resolve(cwd, args[0])
    : path.join(webRoot, 'coverage', 'coverage-summary.json');

  if (!fs.existsSync(summaryPath)) {
    errorLog(`[FAIL] Coverage summary not found: ${summaryPath}`);
    return 1;
  }

  let stat;
  try {
    stat = fs.statSync(summaryPath);
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    errorLog(`[FAIL] Failed to stat coverage summary at ${summaryPath}: ${message}`);
    return 1;
  }

  if (!stat.isFile()) {
    errorLog(`[FAIL] Coverage summary path is not a regular file: ${summaryPath}`);
    return 1;
  }

  let rawText;
  try {
    rawText = fs.readFileSync(summaryPath, 'utf8');
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    errorLog(`[FAIL] Failed to read coverage summary at ${summaryPath}: ${message}`);
    return 1;
  }

  let summary;
  try {
    summary = JSON.parse(rawText);
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    errorLog(`[FAIL] Failed to parse coverage summary at ${summaryPath}: ${message}`);
    return 1;
  }

  const result = evaluateCoverageSummary(summary, webRoot, thresholds);
  if (result.error) {
    errorLog(`[FAIL] ${result.error} at ${summaryPath}`);
    return 1;
  }

  if (!result.ok) {
    errorLog(
      `[FAIL] Per-file coverage gate failed for ${result.violations.length} of ${result.fileCount} file(s):`
    );
    for (const { relPath, failedMetrics } of result.violations) {
      errorLog(`  - ${relPath}: ${failedMetrics.join(', ')}`);
    }
    return 1;
  }

  log(
    `[OK] Per-file coverage gate passed (${result.fileCount} files; floors: lines>=${thresholds.lines}%, branches>=${thresholds.branches}%, functions>=${thresholds.functions}%, statements>=${thresholds.statements}%).`
  );
  return 0;
}

const isDirectExecution =
  Boolean(process.argv[1]) && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isDirectExecution) {
  process.exit(runCoverageCheck());
}
