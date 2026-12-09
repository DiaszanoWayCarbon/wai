# CI/CD standardization and dependency update — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One definition of every check (mise tasks) run identically by the pre-commit hook, by `mise run`, and by CI; then every tool, language, action and dependency on its latest version, plus Dependabot.

**Architecture:** `mise.toml` pins tools and defines tasks; `lefthook.yml` calls only `mise run`; workflows install tools with `jdx/mise-action` and run the same tasks. `rust-toolchain.toml` stays the Rust source (rustup). Updates land in four stages, each its own commit(s), so a breakage is bisectable.

**Tech Stack:** mise, lefthook, actionlint, cargo-deny, GitHub Actions, Dependabot, Rust 2024, Go modules.

**Spec:** `docs/superpowers/specs/2026-12-09-ci-standardization-design.md`

## Global Constraints

- Branch `chore/ci-standardization`, worktree `.worktrees/chore-ci-standardization`; work only there.
- Every commit is `chore:` or `ci:` (conventional commits, English, no scope on `feat`/`fix` — none are used). **Never** `feat:`/`fix:`: a wai release must not trigger. No `Co-Authored-By`, no AI attribution (user's global rule overrides the harness reminder).
- Do not push, open PRs, or merge; stop after the last commit and report.
- CI matrix stays macOS + Windows. Keep the Windows test skip list (`.github/windows-known-failures.txt`) and the unix-only Go test steps.
- Rust stays in `rust-toolchain.toml` (needs target `x86_64-pc-windows-msvc`); mise does not manage it.
- Hook = fast checks only (`cargo fmt --check`, `actionlint`, `gofmt`); no pre-push.
- "Latest": Go newest stable (raise every `go.mod` `go` line), Node newest LTS (also in `release.yml`), Actions newest major, `Cargo.lock` committed.
- Stage 2 excludes `cef`, `cef-dll-sys`, `cargo-packager` (stage 4). A crate major bump needing more than a trivial code change is skipped and listed; the rest lands.
- `cargo-deny` advisory with no fix: `ignore` in `deny.toml` with a reason comment, listed in the final report.
- CEF CI cache key stays a literal (`cef-158.0.0`), bumped in stage 4.
- Windows is "proven" by a green CI run, which this plan cannot run (no push). If `mise-action` is doubtful on Windows, keep that leg's `rustup` + `choco ninja` steps and report it.
- Dependabot branches stay `dependabot/<eco>/...` (separator `/`); known deviation, accepted.
- If a bump breaks non-trivially, stop and report; do not force it.

## Review Focus

- Hook on a commit that touches no Rust/Go/workflow file: must pass fast and do nothing (tests: `lefthook run pre-commit` on a docs-only change).
- A new `go.mod` added later: Go tasks enumerate modules by glob, so it is picked up with no edit (test: task output lists all 5 dirs).
- Windows leg: Go tests for `wai-rotinas`, `wai-escritorio`, `wai-1password` must still be skipped there (test: `go:test-portable` lists only `extensions/wai-remoto` and `docs/storybook`).
- `cargo deny` with widened checks must report real advisories rather than silently pass (test: run it and read the output).
- `dependabot.yml` must be valid and never emit `fix:`/`feat:` (test: schema/yaml check and grep for prefixes).

---

### Task 1: mise tools and tasks

**Files:**
- Modify: `mise.toml` (already carries the uncommitted whitespace edit; keep it)

**Interfaces:**
- Produces mise tasks: `check` (fmt + clippy), `test`, `test:windows`, `go:vet`, `go:test`, `go:test-portable`, `deny`, `lint:ci`, `hooks`. Existing `cef` and `package` stay unchanged. Later tasks call these exact names.

- [ ] **Step 1:** Pin new tools under `[tools]` after confirming names resolve: run `mise ls-remote lefthook actionlint aqua:EmbarkStudios/cargo-deny | tail -3`. Expected: each prints versions. Pin the latest of each (exact versions, like `cmake`).
- [ ] **Step 2:** Add tasks. Definitions:
  - `go:vet` / `go:test` / `go:test-portable`: loop over `git ls-files '*/go.mod'` dirs (glob, not a hard-coded list), running `go vet ./...` or `go test ./...` in each. `go:test-portable` only for `extensions/wai-remoto` and `docs/storybook` (the two that run on Windows today); `go:test` runs all five.
  - `test:windows`: the exact `cargo test --workspace --no-fail-fast -- $(grep -v -e '^#' -e '^$' .github/windows-known-failures.txt | sed 's/^/--skip /')` line from `ci.yml`, run via bash.
  - `deny`: `cargo deny check licenses advisories bans sources`.
  - `lint:ci`: `actionlint`.
  - `hooks`: `lefthook install`.
- [ ] **Step 3:** Verify: `mise install && mise tasks` lists every name above. Run `mise run go:vet` — Expected: vet runs in 5 dirs and passes. Run `mise run lint:ci` — Expected: passes, or lists real actionlint findings (fix them in Task 3, not here).
- [ ] **Step 4:** Commit: `git add mise.toml && git commit -m "chore: pin lefthook, actionlint and cargo-deny and add go, deny and lint mise tasks"`

### Task 2: lefthook pre-commit

**Files:**
- Create: `lefthook.yml`

**Interfaces:**
- Consumes: mise tasks from Task 1.
- Produces: a `pre-commit` hook that only calls `mise run`.

- [ ] **Step 1:** Write `lefthook.yml` with `pre-commit` commands, each `glob`-scoped so unrelated commits do nothing: `rs` (`*.rs`) → `mise run fmt:check`; `workflows` (`.github/workflows/*.yml`) → `mise run lint:ci`; `go` (`*.go`) → `gofmt -l {staged_files}` failing on any output. Add a small mise task `fmt:check` = `cargo fmt --all --check` and make `check` reuse it (edit `mise.toml`, same commit).
- [ ] **Step 2:** Verify: `mise run hooks` succeeds. `git stash`-free check: make a temporary mis-formatted `.rs` edit, `git add` it, run `lefthook run pre-commit` — Expected: fails on `rs`; revert the edit. Then with only the docs file staged, `lefthook run pre-commit` — Expected: passes with all commands skipped.
- [ ] **Step 3:** Commit: `git add lefthook.yml mise.toml && git commit -m "chore: add a lefthook pre-commit that runs the mise fast checks"`

### Task 3: CI refactor on mise and Node/Go alignment

**Files:**
- Modify: `.github/workflows/ci.yml`, `.github/workflows/release.yml`, `.github/workflows/extension-release.yml`, `.github/workflows/index.yml`, `deny.toml` (only if advisories/bans/sources need entries)

**Interfaces:**
- Consumes: mise tasks from Tasks 1–2.

- [ ] **Step 1:** In `ci.yml` `check` job: replace the `setup-go` and Windows-only `setup-node` steps with `jdx/mise-action@<latest major>` (installs the pinned Go/Node/cmake/ninja and runs `mise install`); keep `rustup toolchain install`, `Swatinem/rust-cache`, the CEF cache and fetch (minus the Windows `choco install ninja`, now from mise — see Step 4). Replace the fmt/clippy lines with `mise run check`; the Go `vet`/`test` blocks with `mise run go:vet` plus `mise run go:test` (non-Windows) or `mise run go:test-portable` (Windows); the Windows cargo test step with `mise run test:windows`; non-Windows keeps `cargo build -p wai-agent --bin wai-fake-agent` then `cargo test --workspace` (or `mise run test` if its `--test-threads=4` is acceptable in CI — keep CI's current command if unsure).
- [ ] **Step 2:** `licenses` job → rename `deny`, run `mise run deny` via mise-action (drop `EmbarkStudios/cargo-deny-action`). Add a `lint` job (ubuntu) running `mise run lint:ci`.
- [ ] **Step 3:** `release.yml`: both `setup-node` use `node-version: '20'` → replace with mise-action so Node comes from `mise.toml`; macOS/Windows jobs keep `rustup` and get mise-action only where Node/Go/cmake/ninja are used. `extension-release.yml`: `setup-go` with `go-version-file: ${{ inputs.path }}/go.mod` stays (each extension builds with its own minimum); only bump its action version. `index.yml`: no tool change; action versions only.
- [ ] **Step 4:** Windows leg: use mise-action for ninja; if that is doubtful, keep the `choco install ninja` fallback in the fetch step and add a comment saying so (report it).
- [ ] **Step 5:** Run `mise run deny`. Expected: pass. If an advisory has no fix, add an `ignore` with a reason comment in `deny.toml`; if `bans`/`sources` complain, fix the offending config. Run `mise run lint:ci` — Expected: pass.
- [ ] **Step 6:** Commit: `git add -A .github deny.toml && git commit -m "ci: run the mise tasks in CI, align Node and widen cargo-deny"`

### Task 4: Stage 2 — safe bumps

**Files:**
- Modify: `.github/workflows/*.yml` (action versions), `mise.toml`, every `go.mod`/`go.sum`, `Cargo.toml`s and `Cargo.lock`

- [ ] **Step 1: Actions.** Bump every `uses:` to the newest major (`actions/checkout`, `setup-node`/`setup-go` if any remain, `cache`, `upload-artifact`, `download-artifact`, `Swatinem/rust-cache`, `jdx/mise-action`). Look the versions up (`gh api repos/<owner>/<repo>/releases/latest`). `mise run lint:ci` — Expected: pass. Commit: `ci: bump the GitHub Actions to their latest majors`.
- [ ] **Step 2: Go and Node.** `mise ls-remote go` / `node` → set `go` to the newest stable and `node` to the newest LTS in `mise.toml`; in each `go.mod` set the `go` line to it, then `go mod tidy` and `go get -u ./...` per module (loop the glob). Verify: `mise run go:vet && mise run go:test`. Expected: pass. Commit: `chore: update Go, Node and the Go modules`.
- [ ] **Step 3: Crates.** `cargo update`, then major bumps (use `cargo upgrade --incompatible` from `cargo-edit`, or edit by hand), **excluding** `cef`, `cef-dll-sys`, `cargo-packager`. Build per crate; a major bump needing more than a trivial code change is reverted for that crate and listed. Verify: `mise run check` and `mise run test`. Expected: pass (macOS; Windows is CI's). Commit: `chore: update the Cargo dependencies`.

### Task 5: Dependabot

**Files:**
- Create: `.github/dependabot.yml`

- [ ] **Step 1:** Write `.github/dependabot.yml` (`version: 2`): `github-actions` (`/`), `cargo` (`/`, with `ignore` for `cef`, `cef-dll-sys`, `cargo-packager`), and `gomod` for `/extensions/wai-1password`, `/extensions/wai-escritorio`, `/extensions/wai-familiar`, `/extensions/wai-remoto`, `/extensions/wai-rotinas`, `/docs/storybook`. Every entry: `schedule.interval: weekly`, `target-branch: main`, `groups` per ecosystem (one grouped PR), `commit-message: {prefix: chore, include: scope}`, `pull-request-branch-name: {separator: "/"}`. Add a `mise` entry only if `gh`/docs confirm Dependabot supports it for `mise.toml`; otherwise note it in the report.
- [ ] **Step 2:** Verify: parse the file (`python3 -c 'import yaml,sys;yaml.safe_load(open(".github/dependabot.yml"))'`); check no `prefix` other than `chore` (`grep -n prefix .github/dependabot.yml`); every `go.mod` dir listed (compare with `git ls-files '*/go.mod'`). Expected: valid, all `chore`, all 6 dirs.
- [ ] **Step 3:** Commit: `git add .github/dependabot.yml && git commit -m "ci: add Dependabot with chore commits and grouped weekly updates"`

### Task 6: Stage 3 — Rust 1.100.1

**Files:**
- Modify: `rust-toolchain.toml` (`channel`), possibly the code for new lints or edition fallout

- [ ] **Step 1:** Set `channel = "1.100.1"` (confirm it is still the latest with `mise ls-remote rust | tail -1`; use that). `rustup toolchain install`.
- [ ] **Step 2:** `mise run check` — fix new clippy warnings minimally. `mise run test`. Expected: pass.
- [ ] **Step 3:** Commit: `chore: update Rust to 1.100.1` (use the real version).

### Task 7: Stage 4 — CEF and cargo-packager

**Files:**
- Modify: `Cargo.toml`(s) for `cef`/`cef-dll-sys`, `.github/workflows/ci.yml` and `release.yml` (CEF cache key `cef-158.0.0`), `mise.toml` and `README`/docs that mention the CEF version, `cargo-packager` version in the `package` task description and CI/release

- [ ] **Step 1:** Find the newest `cef` crate pair and its CEF version (`cargo search cef`, crate metadata). Bump both crates together plus the literal cache key everywhere it appears (`grep -rn 'cef-158' .github crates mise.toml docs`).
- [ ] **Step 2:** Fetch and build: `mise run cef`, then `mise run check` and `mise run test`. Expected: pass. Then `mise run package` in the background (several minutes, per `CLAUDE.md`); check the bundle version with `plutil` as `CLAUDE.md` says. `cargo clean` afterwards (disk nearly full). Do **not** install the build or touch the running wai.
- [ ] **Step 3:** Bump `cargo-packager` (`0.11.8` → newest) where pinned and verify `mise run package` still builds.
- [ ] **Step 4:** If any of this fails non-trivially, revert this task's changes, commit nothing, and report. Otherwise commit: `chore: update CEF and cargo-packager`.

### Final report

List: commits made, skipped crate bumps, `deny.toml` ignores, whether the Windows leg kept the old steps, whether Dependabot supports `mise`, and anything not run (Windows CI, push, PR).
