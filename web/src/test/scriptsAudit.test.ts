import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';

interface CoverageModule {
  PER_FILE_THRESHOLDS: Record<'lines' | 'branches' | 'functions' | 'statements', number>;
  evaluateCoverageSummary: (
    summary: unknown,
    webRoot: string,
    thresholds?: Record<'lines' | 'branches' | 'functions' | 'statements', number>
  ) => {
    ok: boolean;
    error: string | null;
    fileCount: number;
    violations: Array<{ relPath: string; failedMetrics: string[] }>;
  };
  runCoverageCheck: (
    argv?: string[],
    options?: {
      webRoot?: string;
      cwd?: string;
      log?: (msg: string) => void;
      errorLog?: (msg: string) => void;
    }
  ) => number;
}

const coverageScriptPath = path.resolve('scripts/check-per-file-coverage.mjs');
const coverageModule = (await import(
  /* @vite-ignore */ pathToFileURL(coverageScriptPath).href
)) as CoverageModule;

const tempDirs: string[] = [];

function makeTempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'strmflow-scripts-test-'));
  tempDirs.push(dir);
  return dir;
}

afterEach(() => {
  while (tempDirs.length > 0) {
    const dir = tempDirs.pop();
    if (dir && fs.existsSync(dir)) {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }
});

describe('scripts/check-per-file-coverage.mjs', () => {
  const webRoot = '/repo/web';

  it('passes valid summaries and skips zero-total metrics', () => {
    const result = coverageModule.evaluateCoverageSummary(
      {
        total: { lines: { total: 10, pct: 100 } },
        '/repo/web/src/alpha.ts': {
          lines: { total: 10, pct: 85 },
          branches: { total: 0, pct: 0 },
          functions: { total: 4, pct: 50 },
          statements: { total: 10, pct: 85 },
        },
      },
      webRoot
    );

    expect(result).toEqual({
      ok: true,
      error: null,
      fileCount: 1,
      violations: [],
    });
  });

  it('rejects threshold violations, NaN percentages, and missing/malformed metric entries', () => {
    const result = coverageModule.evaluateCoverageSummary(
      {
        '/repo/web/src/low.ts': {
          lines: { total: 10, pct: 69.9 },
          branches: { total: 2, pct: Number.NaN },
          functions: { total: 2, pct: 10 },
          statements: null,
        },
        '/repo/web/src/corrupt.ts': 'not-an-object',
      },
      webRoot
    );

    expect(result.ok).toBe(false);
    expect(result.fileCount).toBe(2);
    expect(result.violations).toEqual([
      {
        relPath: 'src/corrupt.ts',
        failedMetrics: ['invalid metrics object'],
      },
      {
        relPath: 'src/low.ts',
        failedMetrics: [
          'lines: 69.90% < 70%',
          'branches: NaN% < 55%',
          'functions: 10.00% < 15%',
          'statements: missing metric',
        ],
      },
    ]);
  });

  it('handles missing file, invalid JSON, empty summary, and CLI exit codes', () => {
    const dir = makeTempDir();
    const missingFile = path.join(dir, 'does-not-exist.json');
    const errors: string[] = [];
    const logs: string[] = [];

    expect(
      coverageModule.runCoverageCheck([missingFile], {
        webRoot: dir,
        log: (m) => logs.push(m),
        errorLog: (m) => errors.push(m),
      })
    ).toBe(1);
    expect(errors[0]).toContain('Coverage summary not found');

    const badJsonFile = path.join(dir, 'bad.json');
    fs.writeFileSync(badJsonFile, '{invalid', 'utf8');
    errors.length = 0;
    expect(
      coverageModule.runCoverageCheck([badJsonFile], {
        webRoot: dir,
        errorLog: (m) => errors.push(m),
      })
    ).toBe(1);
    expect(errors[0]).toContain('Failed to parse coverage summary');

    const emptyFile = path.join(dir, 'empty.json');
    fs.writeFileSync(emptyFile, JSON.stringify({ total: {} }), 'utf8');
    errors.length = 0;
    expect(
      coverageModule.runCoverageCheck([emptyFile], {
        webRoot: dir,
        errorLog: (m) => errors.push(m),
      })
    ).toBe(1);
    expect(errors[0]).toContain('Coverage summary contains no source files');

    const passingFile = path.join(dir, 'passing.json');
    fs.writeFileSync(
      passingFile,
      JSON.stringify({
        [path.join(dir, 'src', 'ok.ts')]: {
          lines: { total: 10, pct: 90 },
          branches: { total: 4, pct: 75 },
          functions: { total: 2, pct: 100 },
          statements: { total: 10, pct: 90 },
        },
      }),
      'utf8'
    );
    const cli = spawnSync(process.execPath, [coverageScriptPath, passingFile], {
      encoding: 'utf8',
    });
    expect(cli.status).toBe(0);
    expect(cli.stdout).toContain('[OK] Per-file coverage gate passed (1 files');
  });
});

describe('Python frontend helper scripts', () => {
  const pythonBin =
    spawnSync('python3', ['--version'], { encoding: 'utf8' }).status === 0 ? 'python3' : 'python';

  it('validates slice-cjk-font.py pure helpers and error handling without fontTools', () => {
    const dir = makeTempDir();
    const pythonSnippet = `
import importlib.util, pathlib, sys
spec = importlib.util.spec_from_file_location("slice_cjk_font", "scripts/slice-cjk-font.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

assert mod.format_unicode_range([]) == ""
assert mod.format_unicode_range([0x4E00, 0x4E01, 0x4E02, 0x4E10]) == "U+4E00-4E02, U+4E10"

tmp = pathlib.Path(${JSON.stringify(dir)})
src_dir = tmp / "src"
(src_dir / "components" / "shell").mkdir(parents=True)
(src_dir / "components" / "shell" / "Nav.tsx").write_text("仪表", encoding="utf-8")
(src_dir / "components" / "Panel.tsx").write_text("同步", encoding="utf-8")
(src_dir / "components" / "Panel.test.tsx").write_text("测试", encoding="utf-8")

font_cps = {ord(c) for c in "仪表同步测试盘。"}
tiers = mod.build_tiers(src_dir, font_cps)
tier_map = dict(tiers)
assert set(tier_map["core"]) == {ord("仪"), ord("表"), ord("。")}
assert set(tier_map["ui"]) == {ord("同"), ord("步")}
ext_union = set().union(*(cps for name, cps in tiers if name.startswith("ext-")))
assert ext_union == {ord("测"), ord("试"), ord("盘")}

css_path = tmp / "fonts.css"
css_path.write_text("/* header */\\n" + mod.CSS_START_MARKER + "\\nold\\n" + mod.CSS_END_MARKER + "\\n", encoding="utf-8")
block = mod.render_css_block([("core", {0x4E00})])
mod.update_fonts_css(css_path, block)
updated = css_path.read_text(encoding="utf-8")
assert "noto-sans-sc-core.woff2" in updated and "U+4E00" in updated

bad_css = tmp / "bad.css"
bad_css.write_text("body { color: red; }", encoding="utf-8")
try:
    mod.update_fonts_css(bad_css, block)
    raise AssertionError("expected RuntimeError")
except RuntimeError as exc:
    assert "Could not locate Noto Sans SC Variable" in str(exc)
`;
    const res = spawnSync(pythonBin, ['-B', '-c', pythonSnippet], { encoding: 'utf8' });
    expect(res.stderr).toBe('');
    expect(res.status).toBe(0);
  });

  it('validates audit-contrast.py port picker, 4-theme list, and fail-fast server wait', () => {
    const pythonSnippet = `
import importlib.util, subprocess, sys
spec = importlib.util.spec_from_file_location("audit_contrast", "scripts/audit-contrast.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

assert mod.THEMES == ("fog-light", "mist-light", "soft-graphite", "carbon-dark")
free_port = mod.pick_free_port("")
assert 1 <= free_port <= 65535
assert mod.pick_free_port("4199") == 4199

try:
    mod.pick_free_port("70000")
    raise AssertionError("expected ValueError")
except ValueError:
    pass

exited_proc = subprocess.Popen(
    [sys.executable, "-c", "import sys; sys.stderr.write('boom'); sys.exit(3)"],
    stdout=subprocess.DEVNULL,
    stderr=subprocess.PIPE,
)
exited_proc.wait()
try:
    mod.wait_for_server("http://127.0.0.1:1", proc=exited_proc, timeout=5.0)
    raise AssertionError("expected RuntimeError")
except RuntimeError as exc:
    assert "exited early with code 3" in str(exc)
    assert "boom" in str(exc)
`;
    const res = spawnSync(pythonBin, ['-B', '-c', pythonSnippet], { encoding: 'utf8' });
    expect(res.stderr).toBe('');
    expect(res.status).toBe(0);
  });
});
