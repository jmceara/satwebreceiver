# Security test results

Task 125. One section per release or recorded run, newest first, with the date, the version, the platform
and the result of each part of the suite ([security-tests.md](security-tests.md)).

## Local first run — 2026-12-23, version 0.1.0 (commit 47567e73 plus task 125), Windows x86_64, `dev` profile

| Part | Result |
|---|---|
| `security` (new suite: matrix 4 tests, API-input fuzzing 3 292 requests with seed `0x5eed202612120125`, abuse 4 tests, leakage 1 test; the 45 s probe skipped) | 11 passed, 0 failed, about 3 s |
| `rest_security` | 9 passed |
| `websocket_security` | 9 passed |
| `rate_limit` | 7 passed |
| `parser_fuzz` (60 000 rounds) | 3 passed |
| `auth` | 18 passed |
| Header-timeout probe (`SWR_SECURITY_LONG=1`, 45 s) | **failed**: the connection was still open after 45 s — finding of Medium severity, task 343 |
| Short libFuzzer runs of every target | **not run** locally (`cargo-fuzz` not installed on this machine); the `security` job of CI runs them. The targets themselves were last run on 2026-11-14 and later, see [testing.md](../development/testing.md#rust-test-conventions) |
| Run in CI | pending: the first CI run of the `security` job is recorded here when the repository's CI executes it |

Findings: one (the header timeout above). No test was removed or relaxed to pass; two corrections were made to
the tests while writing them (a log export that legitimately contains earlier refusal lines is not itself a
refusal; the leakage test plants secrets in log fields, not in free text, see Limits in the test document).
