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
  it('validates CLI arguments, directory paths, invalid totals/percentages, and invalid thresholds', () => {
    const dir = makeTempDir();
    const errors: string[] = [];
    const logs: string[] = [];

    expect(
      coverageModule.runCoverageCheck(['--help'], {
        webRoot: dir,
        log: (m) => logs.push(m),
        errorLog: (m) => errors.push(m),
      })
    ).toBe(0);
    expect(logs[0]).toContain('Usage:');
    expect(errors).toHaveLength(0);

    expect(
      coverageModule.runCoverageCheck(['--unknown-flag'], {
        webRoot: dir,
        errorLog: (m) => errors.push(m),
      })
    ).toBe(2);
    expect(errors[0]).toContain('Unknown option: --unknown-flag');

    errors.length = 0;
    expect(
      coverageModule.runCoverageCheck(['a.json', 'b.json'], {
        webRoot: dir,
        errorLog: (m) => errors.push(m),
      })
    ).toBe(2);
    expect(errors[0]).toContain('Expected at most one coverage summary path');

    errors.length = 0;
    expect(
      coverageModule.runCoverageCheck(['   '], {
        webRoot: dir,
        errorLog: (m) => errors.push(m),
      })
    ).toBe(2);
    expect(errors[0]).toContain('non-empty string');

    errors.length = 0;
    expect(
      coverageModule.runCoverageCheck([dir], {
        webRoot: dir,
        errorLog: (m) => errors.push(m),
      })
    ).toBe(1);
    expect(errors[0]).toContain('not a regular file');

    const corruptMetrics = coverageModule.evaluateCoverageSummary(
      {
        '/repo/web/src/corrupt-values.ts': {
          lines: { total: -1, pct: 80 },
          branches: { total: 2, pct: 120 },
          functions: { total: 2, pct: -5 },
          statements: { total: 10, pct: 90 },
        },
      },
      webRoot
    );
    expect(corruptMetrics.ok).toBe(false);
    expect(corruptMetrics.violations).toEqual([
      {
        relPath: 'src/corrupt-values.ts',
        failedMetrics: [
          'lines: invalid total (-1)',
          'branches: 120% < 55%',
          'functions: -5% < 15%',
        ],
      },
    ]);

    const badThreshold = coverageModule.evaluateCoverageSummary(
      {
        '/repo/web/src/ok.ts': {
          lines: { total: 10, pct: 90 },
          branches: { total: 2, pct: 80 },
          functions: { total: 2, pct: 80 },
          statements: { total: 10, pct: 90 },
        },
      },
      webRoot,
      { lines: Number.NaN, branches: 55, functions: 15, statements: 70 }
    );
    expect(badThreshold.ok).toBe(false);
    expect(badThreshold.error).toContain('Invalid threshold for lines');

    const cliUnknown = spawnSync(process.execPath, [coverageScriptPath, '--bogus'], {
      encoding: 'utf8',
    });
    expect(cliUnknown.status).toBe(2);
    expect(cliUnknown.stderr).toContain('Unknown option: --bogus');
  });
});

describe('Python frontend helper scripts', () => {
  const pythonBin =
    spawnSync('python3', ['--version'], { encoding: 'utf8' }).status === 0 ? 'python3' : 'python';

  it('validates slice-cjk-font.py pure helpers, path safety, CLI args, and error handling without fontTools', () => {
    const dir = makeTempDir();
    const pythonSnippet = `
import importlib.util, pathlib, sys
spec = importlib.util.spec_from_file_location("slice_cjk_font", "scripts/slice-cjk-font.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

assert mod.format_unicode_range([]) == ""
assert mod.format_unicode_range([0x4E00, 0x4E01, 0x4E02, 0x4E10]) == "U+4E00-4E02, U+4E10"

for bad_cp in (-1, 0x110000):
    try:
        mod.format_unicode_range([bad_cp])
        raise AssertionError("expected ValueError for invalid codepoint")
    except ValueError:
        pass

tmp = pathlib.Path(${JSON.stringify(dir)}) / "test"
src_dir = tmp / "src"
(src_dir / "components" / "shell").mkdir(parents=True)
(src_dir / "test").mkdir(parents=True)
(src_dir / "components" / "shell" / "Nav.tsx").write_text("仪表", encoding="utf-8")
(src_dir / "components" / "Panel.tsx").write_text("同步", encoding="utf-8")
(src_dir / "components" / "Panel.test.tsx").write_text("测试", encoding="utf-8")
(src_dir / "test" / "Helper.ts").write_text("盘", encoding="utf-8")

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

half_marker_css = tmp / "half.css"
half_marker_css.write_text(mod.CSS_START_MARKER + "\\nonly start\\n", encoding="utf-8")
try:
    mod.update_fonts_css(half_marker_css, block)
    raise AssertionError("expected RuntimeError for missing end marker")
except RuntimeError as exc:
    assert "Malformed Noto Sans SC Variable slice markers" in str(exc)

inverted_marker_css = tmp / "inverted.css"
inverted_marker_css.write_text(mod.CSS_END_MARKER + "\\n" + mod.CSS_START_MARKER + "\\n", encoding="utf-8")
try:
    mod.update_fonts_css(inverted_marker_css, block)
    raise AssertionError("expected RuntimeError for inverted markers")
except RuntimeError as exc:
    assert "Malformed Noto Sans SC Variable slice markers" in str(exc)

missing_input = tmp / "missing.woff2"
assert mod.main(["--input", str(missing_input), "--src-dir", str(src_dir), "--css", str(css_path)]) == 2

dummy_font = tmp / "dummy.woff2"
dummy_font.write_bytes(b"")
out_file_conflict = tmp / "out-as-file"
out_file_conflict.write_text("not a dir", encoding="utf-8")
assert mod.main(["--input", str(dummy_font), "--src-dir", str(tmp / "no-src"), "--css", str(css_path)]) == 2
assert mod.main(["--input", str(dummy_font), "--src-dir", str(src_dir), "--css", str(tmp / "no.css")]) == 2
assert mod.main(["--input", str(dummy_font), "--src-dir", str(src_dir), "--css", str(css_path), "--out-dir", str(out_file_conflict)]) == 2
`;
    const res = spawnSync(pythonBin, ['-B', '-c', pythonSnippet], { encoding: 'utf8' });
    expect(res.status).toBe(0);
    expect(res.stderr).toContain('input font file not found');
    expect(res.stderr).toContain('source directory not found');
    expect(res.stderr).toContain('CSS file not found');
    expect(res.stderr).toContain('output path is not a directory');

    const helpRes = spawnSync(pythonBin, ['-B', 'scripts/slice-cjk-font.py', '--help'], {
      encoding: 'utf8',
    });
    expect(helpRes.status).toBe(0);
    expect(helpRes.stdout).toContain('--input');
    expect(helpRes.stdout).toContain('--src-dir');
  });

  it('validates audit-contrast.py CLI flags, port picker, 4-theme list, and fail-fast server wait', () => {
    const dir = makeTempDir();
    const pythonSnippet = `
import importlib.util, pathlib, subprocess, sys
spec = importlib.util.spec_from_file_location("audit_contrast", "scripts/audit-contrast.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

assert mod.THEMES == ("fog-light", "mist-light", "soft-graphite", "carbon-dark")
free_port = mod.pick_free_port("")
assert 1 <= free_port <= 65535
assert mod.pick_free_port("   ") > 0
assert mod.pick_free_port(" 4199 ") == 4199

for bad_port in ("0", "70000", "abc", "-1"):
    try:
        mod.pick_free_port(bad_port)
        raise AssertionError(f"expected ValueError for {bad_port}")
    except ValueError:
        pass

for bad_timeout in (0, -1.5, float("nan"), float("inf")):
    try:
        mod.wait_for_server("http://127.0.0.1:1", timeout=bad_timeout)
        raise AssertionError(f"expected ValueError for timeout {bad_timeout}")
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
finally:
    if exited_proc.stderr is not None:
        exited_proc.stderr.close()

tmp = pathlib.Path(${JSON.stringify(dir)})
file_as_dir = tmp / "not-a-dir"
file_as_dir.write_text("x", encoding="utf-8")
assert mod.main(["--port", "not-a-number"]) == 2
assert mod.main(["--timeout", "0"]) == 2
assert mod.main(["--screenshot-dir", str(file_as_dir)]) == 2
assert mod.main(["--output-json", str(tmp)]) == 2
`;
    const res = spawnSync(pythonBin, ['-B', '-c', pythonSnippet], { encoding: 'utf8' });
    expect(res.status).toBe(0);
    expect(res.stderr).toContain('AUDIT_PORT must be an integer');
    expect(res.stderr).toContain('--timeout must be a positive finite number');
    expect(res.stderr).toContain('screenshot output path is not a directory');
    expect(res.stderr).toContain('JSON output path is a directory');

    const helpRes = spawnSync(pythonBin, ['-B', 'scripts/audit-contrast.py', '--help'], {
      encoding: 'utf8',
    });
    expect(helpRes.status).toBe(0);
    expect(helpRes.stdout).toContain('--port');
    expect(helpRes.stdout).toContain('--output-json');

    const badFlagRes = spawnSync(pythonBin, ['-B', 'scripts/audit-contrast.py', '--bogus-flag'], {
      encoding: 'utf8',
    });
    expect(badFlagRes.status).toBe(2);
    expect(badFlagRes.stderr).toContain('unrecognized arguments: --bogus-flag');
  });
});
