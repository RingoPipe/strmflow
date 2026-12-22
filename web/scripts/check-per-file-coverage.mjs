import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// Conservative per-file floors calibrated against dev baseline minimums
// (lowest on dev: 70.93% lines/statements, 55.00% branches, 18.18% functions).
// Ratchet these floors upward in this single block as legacy gaps close.
const PER_FILE_THRESHOLDS = {
  lines: 70,
  branches: 55,
  functions: 15,
  statements: 70,
};

const METRICS = /** @type {const} */ (['lines', 'branches', 'functions', 'statements']);

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const webRoot = path.resolve(scriptDir, '..');
const summaryPath = process.argv[2]
  ? path.resolve(process.cwd(), process.argv[2])
  : path.join(webRoot, 'coverage', 'coverage-summary.json');

if (!fs.existsSync(summaryPath)) {
  console.error(`[FAIL] Coverage summary not found: ${summaryPath}`);
  process.exit(1);
}

let summary;
try {
  summary = JSON.parse(fs.readFileSync(summaryPath, 'utf8'));
} catch (error) {
  const message = error instanceof Error ? error.message : String(error);
  console.error(`[FAIL] Failed to parse coverage summary at ${summaryPath}: ${message}`);
  process.exit(1);
}

if (!summary || typeof summary !== 'object' || Array.isArray(summary)) {
  console.error(`[FAIL] Invalid coverage summary structure at ${summaryPath}`);
  process.exit(1);
}

const fileEntries = Object.entries(summary)
  .filter(([key]) => key !== 'total')
  .sort(([a], [b]) => a.localeCompare(b));

if (fileEntries.length === 0) {
  console.error(`[FAIL] Coverage summary contains no source files: ${summaryPath}`);
  process.exit(1);
}

const violations = [];

for (const [filePath, metrics] of fileEntries) {
  if (!metrics || typeof metrics !== 'object') continue;
  const relPath = path.relative(webRoot, filePath).split(path.sep).join('/');
  const failedMetrics = [];

  for (const metricName of METRICS) {
    const metric = metrics[metricName];
    if (!metric || typeof metric !== 'object') continue;
    // Skip metrics with zero measurable items (e.g. files without branches or functions).
    if (metric.total === 0) continue;
    const floor = PER_FILE_THRESHOLDS[metricName];
    if (typeof metric.pct !== 'number' || metric.pct < floor) {
      failedMetrics.push(
        `${metricName}: ${typeof metric.pct === 'number' ? metric.pct.toFixed(2) : String(metric.pct)}% < ${floor}%`
      );
    }
  }

  if (failedMetrics.length > 0) {
    violations.push({ relPath, failedMetrics });
  }
}

if (violations.length > 0) {
  console.error(
    `[FAIL] Per-file coverage gate failed for ${violations.length} of ${fileEntries.length} file(s):`
  );
  for (const { relPath, failedMetrics } of violations) {
    console.error(`  - ${relPath}: ${failedMetrics.join(', ')}`);
  }
  process.exit(1);
}

console.log(
  `[OK] Per-file coverage gate passed (${fileEntries.length} files; floors: lines>=${PER_FILE_THRESHOLDS.lines}%, branches>=${PER_FILE_THRESHOLDS.branches}%, functions>=${PER_FILE_THRESHOLDS.functions}%, statements>=${PER_FILE_THRESHOLDS.statements}%).`
);
