# CI/CD standardization and dependency update — design

Date: 2026-12-09. Status: approved approach, doc pending review.

## Intent

Keep wai up to date and standardized. Today the same checks are written in three places
(`mise.toml` tasks, `.github/workflows/*.yml`, the developer's head), tool versions disagree
between files, and nothing runs before a commit, so `fmt`/`clippy` failures only show in CI.
After this work there is one definition of each check, run identically by the pre-commit hook,
by `mise run`, and by CI; and every tool, language and dependency is on its latest version.

## Goals

- One source of truth for tool versions (`mise.toml`) and for check commands (mise tasks).
- A pre-commit hook (lefthook) that calls `mise run` tasks; no command text of its own.
- CI workflows set up tools with `jdx/mise-action` and run the same tasks.
- Versions aligned: Node (20 in `release.yml`, 22 elsewhere), Go (`go.mod` files span 1.22–1.25;
  CI `setup-go` reads `extensions/wai-rotinas/go.mod`, which is 1.22 while `wai-remoto` needs 1.25).
- Everything on latest: GitHub Actions majors, Go, Node, Go modules, Cargo crates, Rust
  (1.99.1 → 1.100.1), then CEF.
- Fill the mise gaps: tasks for Go vet/test per extension, `cargo-deny`, workflow lint
  (`actionlint`), hook install; tools `lefthook`, `actionlint`, `cargo-deny` pinned.
- Widen `cargo-deny` in CI from `licenses` only to `licenses advisories bans sources`
  (adjusting `deny.toml` as needed).

- Dependabot (`.github/dependabot.yml`), weekly, grouped, targeting `development` (the release flow merges there first; `main` is fast-forwarded), for: `cargo` (`/`),
  `github-actions` (`/`), and `gomod` for each of the 5 `go.mod` dirs (`/extensions/*`,
  `/docs/storybook`); `mise` too if the ecosystem is supported for `mise.toml` (builder verifies).
  - Commits follow conventional commits: `commit-message.prefix: "chore"` with `include: scope`
    gives `chore(deps): bump ...` (`chore(deps-dev)` for dev deps). Never `fix:`/`feat:`, so a
    Dependabot merge never triggers a wai release; extension dirs also use `chore`.
  - Branches: Dependabot cannot rename its prefix; it always creates `dependabot/<ecosystem>/<dep>-<version>`.
    Only the separator is configurable (`pull-request-branch-name.separator: "/"`), so branches become
    `dependabot/cargo/serde/1.0.x`. This is the closest to conventional branches; it is a known
    deviation from `chore/...` and is accepted.
  - Ignore `cef`, `cef-dll-sys` and `cargo-packager` until stage 4, so they do not race the manual bump.
  - Stage 2 (manual bump) lands first, so Dependabot opens only incremental PRs afterwards.

## Non-goals

- No new test suites, no release-process redesign (`release.yml` versioning from conventional
  commits stays; the placeholder `Cargo.toml` version stays).
- No change to the extension release flow (`<id>-v<version>` tags) beyond tool setup and action bumps.
- mise does not take over Rust: `rust-toolchain.toml` stays (rustup is needed for the
  `x86_64-pc-windows-msvc` target and components).

## Anti-goals (failure even if it "works")

- A local command that differs from what CI runs.
- A hook slow enough that people use `--no-verify` (keep it to fast checks: fmt, and changed-file
  scoped lint; clippy/tests are `mise run check/test`, run by CI and on pre-push at most).
- A big-bang update where one breakage hides another.
- Breaking the Windows CI leg or the macOS `.app` packaging.

## Constraints

- CI matrix is macOS + Windows; Windows has known test failures (`.github/windows-known-failures.txt`)
  and skips Go tests for several extensions. Task definitions must keep these OS conditions.
- CEF is pinned in two places: the CI cache key (`cef-158.0.0`) and the `cef-dll-sys`/cef crates;
  it needs `CEF_PATH`, cmake and ninja.
- `mise.toml` currently has an uncommitted whitespace-only edit (comment alignment); keep it.
- Repo conventions: conventional commits in English, no scope on `feat:`/`fix:`, CI changes as
  `chore:`/`ci:`; branch under `.worktrees/` via `wt`; no AI attribution lines (user's global rule).
- Releases publish from `main`; extensions never trigger a wai release (commit them as `chore:`).

## Approaches considered

1. **mise as the single source (chosen).** `mise.toml` pins tools and defines tasks; lefthook
   calls `mise run`; CI uses `jdx/mise-action` and runs the same tasks. Trade-off: CI depends on
   mise, and the Windows leg must be proven.
2. Python `pre-commit` framework + separate CI. Rejected: needs Python, duplicates commands.
3. lefthook + cleaned `ci.yml` without mise in CI. Rejected: versions stay defined in two places.

## Decided

- Approach 1. Update order, each stage its own commit/PR so a failure is bisectable:
  1. Standardization: mise tools + tasks, lefthook, CI refactor, Node/Go alignment, deny widening.
  2. Safe bumps: Actions to latest major, Go, Node, `go get -u` per module, `cargo update`
     (and `cargo upgrade`-style major bumps of crates).
  3. Rust 1.99.1 → 1.100.1.
  4. CEF last and separate; only merged if build and tests pass.
- Branch `chore/ci-standardization` (worktree `.worktrees/chore-ci-standardization`, from `main`;
  there is no local `development`). All stages use `chore:`/`ci:` commits, so none triggers a wai
  release; the user decides when to release.
- If a bump breaks in a non-trivial way, stop and report instead of forcing it.

## Calls made by the author (not yet confirmed by the user)

- Hooks: pre-commit runs only fast checks (`cargo fmt --check`, `actionlint` on changed workflows,
  `gofmt` on changed Go files). No pre-push; clippy and tests stay in `mise run check/test` and CI.
- Windows "proven" = a green CI run on the PR. If `mise-action` fails on the Windows leg, that leg
  keeps its current `rustup` + `choco ninja` steps and the gap is reported.
- "Latest": Go = newest stable, and the `go.mod` `go` lines are raised to it; Node = newest LTS
  (also used by `release.yml`); Actions = newest major; `Cargo.lock` stays committed.
- Stage 2 excludes the `cef`/`cef-dll-sys` pair and `cargo-packager` (both move in stage 4).
- A crate major bump that needs more than a trivial code change is skipped and listed; the rest of
  stage 2 still lands.
- The CEF CI cache key stays a literal, bumped in stage 4.
- `cargo-deny` advisories: fix by upgrading; an advisory with no fix gets an `ignore` in `deny.toml`
  with a reason comment, and is listed in the PR so it is visible.
- The uncommitted `mise.toml` whitespace edit goes into the stage 1 commit.

## Left to the builder

- Hook tool detail (lefthook config shape, which hooks: pre-commit vs pre-push).
- Exact task names and granularity, how Go extensions are enumerated (glob over `go.mod`).
- Whether `rust-toolchain.toml` should be read by mise or only rustup.
- How to handle crate major bumps that need code changes.
- Whether the other workflows (`release.yml`, `extension-release.yml`, `index.yml`) use mise-action
  or only get action-version bumps and Node/Go alignment.
