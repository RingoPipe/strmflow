# Contributing to StrmFlow

Thank you for contributing to **StrmFlow**! To keep the git history clean and consistent across Rust backend and React frontend changes, all commits and pull request titles must follow **Conventional Commits 1.0.0**.

## Commit Message Convention

Every commit header and pull request title must match:

```text
<type>(<scope>)<!>: <description>
```

- **`type`** (required): must be one of:
  - `feat` — new feature
  - `fix` — bug fix
  - `docs` — documentation-only changes
  - `style` — formatting or whitespace changes that do not affect behavior
  - `refactor` — code restructuring without changing external behavior
  - `perf` — performance improvement
  - `test` — adding or updating tests
  - `build` — build system or external dependency changes
  - `ci` — CI/CD workflow and automation changes
  - `chore` — maintenance tasks that do not modify `src/` or `web/src/`
  - `revert` — reverts a previous commit
- **`scope`** (optional): short noun or comma-separated list of nouns in parentheses describing the affected area(s) (e.g., `sync`, `api`, `db`, `db,engine`, `web`, `file-manager`; no spaces or empty segments).
- **`!`** (optional): indicates a breaking change immediately before `:`.
- **`description`** (required): concise summary after `: ` (must not be empty).
- **Exemptions**: for individual commits, only standard automatic Git headers (`Merge branch '...'`, `Merge remote-tracking branch '...'`, `Merge pull request #<number>...`, `Merge tag '...'`, and `Revert "<subject>"`) are exempt unless `--strict` is enabled. Pull request titles are validated with `--strict --allow-revert-commits` (allowing standard `Revert "..."` titles while rejecting `Merge ...` titles).

### Valid Examples

```text
feat(sync): handle incremental overflow
fix(db,engine): coordinate transactional updates
fix!: drop legacy config
perf(db): add parent browse index
docs(contributing): document local git hook setup
ci: add conventional commits pull request gate
```

### Invalid Examples

```text
Fix task sync progress visibility      # missing type and colon
Feat(sync): uppercase type             # type must be lowercase
feat:missing space after colon         # missing space after ':'
feat(): empty scope                    # empty parentheses
fix(db,): trailing comma in scope      # empty/trailing comma in multi-scope
fix(db, engine): space in scope        # spaces are not allowed in scope
update readme                          # non-standard type
```

## Local Git Hook Setup

StrmFlow enforces commit messages using a zero-dependency POSIX shell script (`scripts/check-conventional-commit.sh`) invoked by `.githooks/commit-msg`. No root `package.json` or Node installation is required to run the hook.

Enable the tracked hooks once after cloning:

- **Linux / macOS (sh / bash / zsh)**:
  ```sh
  git config core.hooksPath .githooks
  ```
- **Windows (PowerShell or Git Bash)**:
  ```powershell
  git config core.hooksPath .githooks
  ```

You can also run the validator or its built-in self-test manually at any time:

```sh
sh scripts/check-conventional-commit.sh --message "fix(db,engine): coordinate transactional updates"
sh scripts/check-conventional-commit.sh --strict --message "feat(ci): gate release via reusable workflow"
sh scripts/check-conventional-commit.sh --self-test
```

### Development Toolchain & Local Verification

To match `.github/workflows/ci-checks.yml` and `Dockerfile`, install:

- **Rust**: `1.100.1` (pinned in `rust-toolchain.toml`, with `rustfmt` and `clippy` components; optional `llvm-tools-preview` + `cargo-llvm-cov` for local coverage)
- **Node.js & pnpm**: Node.js `22` + `pnpm@10.12.1` (activated via Corepack)

```sh
# Rust backend format, lint, tests, coverage (CI floor: 76% lines), and build
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo llvm-cov --locked --lcov --output-path lcov.info --fail-under-lines 76
cargo build --locked

# React frontend install, lint, format, typecheck, build, coverage, and E2E
corepack enable && corepack prepare pnpm@10.12.1 --activate
pnpm --dir web install --frozen-lockfile
pnpm --dir web run lint
pnpm --dir web run format:check
pnpm --dir web run typecheck
pnpm --dir web run build
pnpm --dir web run test:coverage
pnpm --dir web run test:e2e
STRMFLOW_BIN=../target/debug/strmflow pnpm --dir web run test:e2e:fullstack
```

### Cross-Platform Build Scripts

Local hook setup works alongside the existing cross-platform build scripts without changing build outputs. Both scripts activate pinned `pnpm@10.12.1` via Corepack and run full CI parity checks (frontend lint, format check, build, `typecheck:test`, `typecheck:e2e`, and `test:coverage`; `check-docs-drift.sh`, `check-conventional-commit.sh`, `check-comment-style.sh`, and `check-test-timing-hygiene.sh` checks/self-tests; `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`, and `cargo test --locked`) before building the release binary:

- **Linux / macOS**: `./build.sh`
- **Windows (PowerShell)**: `.\build.ps1`

Make sure Git preserves LF line endings for shell scripts and hooks (enforced automatically by `.gitattributes`).

### Local CI Quality Gate Scripts

You can run the same zero-dependency POSIX shell guards and Compose validation used in GitHub Actions locally:

```sh
sh scripts/check-docs-drift.sh --self-test && sh scripts/check-docs-drift.sh
docker compose -f docker-compose.yml config -q
sh scripts/check-conventional-commit.sh --self-test
sh scripts/check-comment-style.sh --self-test && sh scripts/check-comment-style.sh --prod
sh scripts/check-comment-style.sh --all --max-violations 686
sh scripts/check-test-timing-hygiene.sh --self-test && sh scripts/check-test-timing-hygiene.sh
sh scripts/smoke-test-binary.sh ./target/release/strmflow
```

To check only newly added comment lines in your branch diff (matching `.github/workflows/comment-style.yml`):

```sh
sh scripts/check-comment-style.sh --range origin/dev...HEAD
```

### Ignoring Formatting Sweeps in `git blame`

If the repository maintains a `.git-blame-ignore-revs` file for bulk formatting commits, you can configure Git locally once so `git blame` skips formatting noise and attributes lines to the original behavioral commits:

```sh
git config blame.ignoreRevsFile .git-blame-ignore-revs
```

## Pull Request & Branch Protection Setup

- **`dev`** is the default development and pull request target branch. Open feature, fix, refactor, and docs PRs against `dev`.
- **`main`** is the stable release branch promoted from `dev` after CI and canary verification pass.

Every pull request and every push to `dev` or `main` automatically runs `.github/workflows/conventional-commits.yml`, which uses the same `scripts/check-conventional-commit.sh` validator (plus `--self-test`) to check:

1. **Validate PR Title** — validates the pull request title with `--strict --allow-revert-commits` so Squash & Merge commits never bypass Conventional Commits.
2. **Validate PR Commits** — validates every commit in the PR range (`base..head`) with `--strict --allow-merge-commits --allow-revert-commits` without checking historical commits already on the base branch.
3. **Validate Push Commits** — validates commits pushed directly to `dev` or `main`.

### Recommended GitHub Branch Protection Settings

In **Settings → Branches → Branch protection rules** (or **Rulesets**) for `main`:

1. Enable **Require status checks to pass before merging**.
2. Add the required checks (note that GitHub prefixes reusable workflow checks from `.github/workflows/ci.yml` with the caller job name `CI Checks`):
   - `Validate PR Title`
   - `Check Comment Style`
   - `CI Checks / frontend`
   - `CI Checks / frontend-e2e`
   - `CI Checks / docs-drift`
   - `CI Checks / rust-fmt`
   - `CI Checks / rust-check`
   - `CI Checks / fullstack-e2e`
   - `CI Checks / rust-check-windows`
   - `CI Checks / rust-check-macos`
   - `CI Checks / rust-check-linux-arm64`
   *(Note: for pull requests targeting `dev`, `.github/workflows/ci.yml` runs `rust-check-windows` in `clippy` mode only when Rust, Cargo, or CI workflow files change, and reserves `rust-check-macos` for `main` PRs, `main` pushes, and `workflow_dispatch`.)*
3. If the repository uses **Squash and merge**, keep `Validate PR Title` as the strict required check; `Validate PR Commits` is optional because the squash commit header on `main` is taken from the PR title.
