# Security tests

Task 125. The automated suite that keeps the hardening of Phase 12 from regressing. Controls it
protects: [baseline.md](baseline.md); threats: [threat-model.md](threat-model.md). Results per
release: [test-results.md](test-results.md).

## What runs

| Part | Where | What it proves |
|---|---|---|
| Endpoint matrix | `crates/swr-api/tests/security/matrix.rs` | Derived from `api_routes()`: every protected route answers `401` to no session, a malformed or empty cookie, a well-formed token the server never issued, a session replayed after sign-out, and the session of a disabled user; every route answers each role as its declared permission says (`403 auth.forbidden` otherwise) and never with an unintended `5xx`; public routes answer anonymous callers without a crash; path tricks (`..`, encoded separators, case, `;`, NUL) never reach a protected resource. A new route is covered without a change to the test |
| API-input fuzzing | `tests/security/api_fuzz.rs` | For every route, as the administrator: hostile and random JSON bodies (deep nesting, huge numbers, prototype keys, invalid UTF-8), hostile query strings and hostile path parameters (traversal, NUL, CRLF, overlong). No panic, no unintended `5xx`, no stack trace, source path or file content in an answer, each request under 5 s. Fixed, printed seed |
| Abuse | `tests/security/abuse.rs` | Session fixation (an identifier chosen by the attacker is never adopted, under both cookie names) and replay (after sign-out, after renewal by a new sign-in, after sign-out everywhere); over a real socket: a 2 MiB body (refused from the declared length alone), a chunked body, 256 KiB of headers and a 64 KiB query string are refused and the server keeps serving; 300 half-sent connections and 20 trickling ones do not delay other clients |
| Secret leakage | `tests/security/leakage.rs` | Canary secrets (the password of every account, a wrong password, a password change, the three session identifiers, a token and a password written to the log under secret-looking field names) are put through the sign-in, the errors, every route as the administrator, the log history, both exports, the diagnostic bundle and the log files on disk; none appears in any of them, nor does a password-hash prefix |
| Message flood, connection limits, handshake abuse | `tests/websocket_security.rs` (task 120) | Run with the suite |
| Request, sign-in and WebSocket rate limits | `tests/rate_limit.rs` (task 121) | Run with the suite |
| Method, origin, content type, size and header checks on every route | `tests/rest_security.rs` (task 119) | Run with the suite |
| Parser of WebSocket client messages | `tests/parser_fuzz.rs` (stable toolchain twin of the libFuzzer target) | Run with the suite |
| Path confinement and upload quarantine | `swr_core::confine` and `swr-storage` tests (task 122) | Run with the workspace tests |

Run the new part locally: `cargo test -p swr-api --test security`. The whole set:
`cargo test -p swr-api --test security --test rest_security --test websocket_security --test rate_limit --test parser_fuzz --test auth`.

## Fuzz targets

`fuzz/` (cargo-fuzz, nightly) already has a target for every parser the specification names; this task adds
no duplicate. Coverage of the scope list:

| Input | Target (or stable twin) |
|---|---|
| Configuration parsing | `config_document` |
| API inputs | `tests/security/api_fuzz.rs` (the router is asynchronous and needs a database fixture, so it is a deterministic test, not a libFuzzer target) |
| WebSocket messages | `ws_client_message`, `tests/parser_fuzz.rs` |
| Uploaded files | `backup_archive`, `image`, `emwin` (ZIP), `lrit_file` |
| Over-the-air protocol parsers (LRIT headers, frames, packets) | `frame_sync`, `error_correction`, `frame_decoding`, `packet_extraction`, `lrit_file`, `rice`, `text` |

## CI

The `security` job of [`ci.yml`](../../.github/workflows/ci.yml) ([ci.md](../development/ci.md)) runs the suite
above and then every fuzz target for 20 s (`cargo +nightly fuzz run <target> -- -max_total_time=20`),
and appears in the test report as its own row. A crash fails the job; the crashing input is in the job log.

## Long runs

Run before a release and record in [test-results.md](test-results.md) (the header-timeout probe also runs in the weekly CI run):

- Every fuzz target for 10 minutes or more: from `fuzz/`, `cargo +nightly fuzz run <target> -- -max_total_time=600`
  (Windows without `cargo-fuzz`: the command in [testing.md](../development/testing.md#rust-test-conventions)).
- The header-timeout probe: `SWR_SECURITY_LONG=1 cargo test -p swr-api --test security -- --nocapture a_connection_that_never_finishes_its_headers`
  (waits up to 45 s; passes after about 10 s, the default header-read timeout, since task 343).

## Findings

| Finding | Severity | Status |
|---|---|---|
| The HTTP server has no header-read or idle timeout: a connection that never finishes its request line and headers is held indefinitely (45 s probe). Other clients are not delayed with 300 such connections; the cost is descriptors and memory per connection | Medium | **Fixed** by task 343: header-read timeout and connection limit on every listener ([network-security.md](network-security.md#connection-limits)); the probe passes (closed after 10 s) |

## Limits

- The logger redacts by **field name** ([logging](../modules/swr-logging.md)); a secret written into the free text
  of a message is not detected. The leakage test therefore plants secrets in fields, and the rule "never log a
  secret" stays a review rule ([baseline.md](baseline.md)).
- The abuse tests run on loopback; behaviour behind a reverse proxy is that of the proxy.
- External penetration testing and the release security audit (task 148) are out of scope.
