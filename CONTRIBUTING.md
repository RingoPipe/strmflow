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
- **Exemptions**: automatic Git `Merge ...` and `Revert ...` headers are exempt.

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
sh scripts/check-conventional-commit.sh --self-test
```

### Cross-Platform Build Scripts

Local hook setup works alongside the existing cross-platform build scripts without changing build outputs:

- **Linux / macOS**: `./build.sh`
- **Windows (PowerShell)**: `.\build.ps1`

Make sure Git preserves LF line endings for shell scripts and hooks (enforced automatically by `.gitattributes`).

### Ignoring Formatting Sweeps in `git blame`

When formatting-only commits are recorded in `.git-blame-ignore-revs`, configure Git locally once so `git blame` skips bulk formatting noise and attributes lines to the original behavioral commits:

```sh
git config blame.ignoreRevsFile .git-blame-ignore-revs
```

## Pull Request & Branch Protection Setup

Every pull request targeting `main` automatically runs `.github/workflows/conventional-commits.yml`, which uses the same `scripts/check-conventional-commit.sh` validator to check:

1. **Validate PR Title** — validates the pull request title so Squash & Merge commits on `main` are always compliant.
2. **Validate PR Commits** — validates every non-merge commit in the PR range (`base..head`) without checking historical commits already on `main`.

### Recommended GitHub Branch Protection Settings

In **Settings → Branches → Branch protection rules** (or **Rulesets**) for `main`:

1. Enable **Require status checks to pass before merging**.
2. Add the required checks:
   - `Validate PR Title`
   - `Validate PR Commits`
   - `frontend`
   - `docs-drift`
   - `rust-fmt`
   - `rust-check`
3. If the repository uses **Squash and merge**, keeping `Validate PR Title` required guarantees the resulting squash commit header on `main` strictly follows Conventional Commits 1.0.0.
