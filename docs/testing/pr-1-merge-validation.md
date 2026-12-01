# PR 1 merge validation

Validation performed on `feat/backend-integration` against merge base
`2b1d4b29c2f78e5a6f5a9742412877e7aaa844ed`.

## Commands and results

- `npm ci --ignore-scripts --no-audit --no-fund`: passed; restored 67 locked packages.
- `npm run test:client`: passed; 4 client API tests.
- `npm run build`: passed; produced `dist/client/index.html`.
- `npm run test:sites`: passed; 5 worker/config/package tests and all required
  Sites artifacts.
- `cargo test --locked --manifest-path backend/Cargo.toml`: passed; 23 tests
  (3 API, 1 persistence, 19 workflow).
- `cargo fmt --manifest-path backend/Cargo.toml -- --check`: passed after
  formatting the committed Rust sources.
- `cargo clippy --locked --manifest-path backend/Cargo.toml --all-targets -- -D
  warnings`: passed.
- `git diff --check <merge-base>..HEAD`: passed.

## Review coverage

The review covered backend persistence and workspace binding, atomic run
admission, interrupted-run recovery, scanner limits and exclusions, native
worker lifecycle and failure handling, local request controls, report delivery,
client polling and mutation error handling, and Sites packaging.

The review follow-up also covered cancellation-safe worker dispatch, Vite
loopback exposure and origin configuration, bounded unsorted directory
traversal, custom data-directory exclusion, canonical database lock aliases,
summary query payloads, pending task-selection races, frontend separation from
the inspected workspace, API-preserving Sites fallback, and portable QA assets.

## Browser smoke

- Opened the Vite app in the browser with the real Rust backend connected.
- Created `PR 1 smoke inspection`, ran all four native stages, viewed the saved
  Markdown report, and confirmed the UI reported a 32-file completed inventory.
- Restarted the backend and fetched the same task and report again. The task
  remained `completed` with 9 activity events and its Markdown report intact.
- The browser panel captured the completed page and report text. Screenshot
  capture itself timed out; no visual capture was added to the PR.

## Known limits

- Filesystem path revalidation is not an atomic descriptor-relative sandbox.
  A concurrent swap that is restored before the next validation is outside the
  current guarantee.
- The worker is a native read-only inspection pipeline; no AI model is connected.
- The one-slot capacity is an implementation choice, not a confirmed ARC
  controller policy.
- Browser smoke verification is recorded separately from executable checks.
