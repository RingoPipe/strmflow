# StrmFlow Engineering & Release Guidelines (`AGENTS.md`)

All AI agents (including Antigravity, Stitch Loop, and contributors) working in this repository MUST follow these rules.

## 1. Branching & Integration Model
- **`dev`** is the default development, PR, and Stitch Loop integration branch. All feature work, bug fixes, refactors, and automated PRs target `dev`.
- **`main`** is the stable release branch. Only promote commits from `dev` to `main` after `dev` CI (Linux + Windows + Frontend + E2E) is green and live/staging verification passes.
- Never mix untested experimental commits directly onto `main`.

## 2. Code, Comment & Documentation Discipline
- **Conventional Commits**: Every commit and PR title must pass `scripts/check-conventional-commit.sh` (e.g., `feat(scope): ...`, `fix(scope): ...`, `perf(scope): ...`, `refactor(scope): ...`, `ci(scope): ...`, `docs(scope): ...`).
- **Comment Style**: Never add numbered list comments (`// 1.`, `// 2.`) in code; keep comments concise and focused on *why* (`scripts/check-comment-style.sh`).
- **Environment Variable Parity**: Any new `STRMFLOW_*` environment variable MUST be documented in `Dockerfile`, `docker-compose.yml`, and `USAGE.md` (`scripts/check-docs-drift.sh`).
- **Zero Secret Leakage**: Never commit API tokens, passwords, private keys, Docker Hub PATs, or personal email addresses. Commit with the repository maintainer identity (`RingoPipe <205068616+RingoPipe@users.noreply.github.com>`).

## 3. Pre-Push Verification
Before pushing changes:
1. Run `cargo fmt --all -- --check` (and `cargo clippy --all-targets --locked -- -D warnings` + relevant `cargo test` when the host toolchain is available).
2. In `web/`, run `pnpm run lint`, `pnpm run format:check`, `pnpm run typecheck:test`, targeted `vitest`, and `pnpm run build`.
3. Never treat a passing Linux-only check as sufficient for cross-platform path/OS code; verify Windows compatibility (`cfg(unix)` / `cfg(windows)` imports and path separators).

## 4. Mandatory Release Checklist (`vX.Y.Z`)
Before creating and pushing any release tag `vX.Y.Z`:
1. **Synchronize Version Numbers**: Update `Cargo.toml`, `Cargo.lock` (package `strmflow`), and `web/package.json` to `X.Y.Z`.
2. **Update `CHANGELOG.md` (Required)**:
   - Move items from `## [Unreleased]` into a new `## [vX.Y.Z] - YYYY-MM-DD` section using standard Keep a Changelog groups (`### 新增`, `### 修复`, `### 变更`).
   - Keep Release notes concise and engineering-toned: no decorative emojis, no marketing bold lead-ins, no bilingual parenthetical headings, and no redundant asset tables duplicating GitHub's Assets list.
   - NEVER publish a GitHub Release with blank notes or only a `Full Changelog` link.
3. **Complete Multi-Platform Assets & Clean Naming**:
   - Official Releases MUST include all 5 major platforms plus `SHA256SUMS.txt`:
     - `strmflow-vX.Y.Z-linux-amd64.tar.gz`
     - `strmflow-vX.Y.Z-linux-arm64.tar.gz`
     - `strmflow-vX.Y.Z-windows-amd64.zip`
     - `strmflow-vX.Y.Z-macos-arm64.tar.gz`
     - `strmflow-vX.Y.Z-macos-amd64.tar.gz`
     - `SHA256SUMS.txt`
   - NEVER expose raw Rust target triples containing `unknown` (such as `x86_64-unknown-linux-gnu`) in published archive filenames.
   - Keep `src/updater/binary.rs` asset suffix matching in sync with `.github/workflows/release.yml`.
4. **Verify All Release Artifacts**:
   - Confirm `Release` workflow (all 5 binary targets + `SHA256SUMS.txt` + structured Release notes) AND `Docker` workflow (`linux/amd64` + `linux/arm64` on both GHCR and Docker Hub) complete 100% green before announcing the release or upgrading production servers.

## 5. CI Efficiency Guardrails
- Keep `rust-check` / `rust-check-windows` parallel with `frontend` in `.github/workflows/ci-checks.yml` (debug builds use `build.rs` fallback UI assets).
- Avoid duplicate Docker image builds on `dev` / `v*` pushes (`.github/workflows/docker.yml` runs standalone `docker-smoke-test` only when `publish` does not run).
