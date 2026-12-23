# Security — index

| Document | Purpose | Consult when |
|---|---|---|
| [baseline.md](baseline.md) | Mandatory controls with identifiers and the milestone from which each is required | In every task that exposes an API or handles files, credentials, network or logs |
| [threat-model.md](threat-model.md) | Assets, trust boundaries, threats and the controls that answer them | When adding a boundary, an input source or a control |
| [authentication.md](authentication.md) | Roles, first access, password hashing, sessions, WebSocket authentication | When designing endpoints and channels; in the authentication tasks (M4) |
| [authorization.md](authorization.md) | Permission catalog, role table, public allow-list, route, channel and menu permissions | When adding or changing an endpoint, a channel or a menu item |
| [network-security.md](network-security.md) | Listening, remote access, Host/Origin checks, CORS, security headers | When changing the server, its headers or its exposure |
| [websocket-security.md](websocket-security.md) | WebSocket handshake, continuous authorization, message set, limits, close codes, channel review (task 120) | When changing the WebSocket endpoint, adding a channel or a client message |
| [rate-limiting.md](rate-limiting.md) | Request rate limits per client address and user, route classes, sign-in throttling, bounded state, configuration, measured defaults and tuning (task 121) | When adding a route (declare its class), changing a limit, or a client is refused with `429` |
| [rest-review.md](rest-review.md) | Review sheet of every REST route: input validation, limits, protections, gaps fixed (task 119) | When adding or changing an endpoint (add its row; a test checks the list) |
| [dependency-audit.md](dependency-audit.md) | Audit jobs and weekly schedule, triage, ignore and update policies, abandoned-dependency criteria, native library tracking, accepted findings (task 123) | When an audit fails, a dependency is added or updated, or a native library version changes |
| [file-protection.md](file-protection.md) | The single path-confinement helper and its symbolic-link policy, the inventory of every file access path, upload quarantine, the start-up permission audit, tests (task 122) | When a path from a request, the database or the configuration is turned into a file, when adding an upload or a writer, or a permission warning appears at start-up |
| [security-tests.md](security-tests.md) | The automated security suite: endpoint matrix from the route registry, API-input fuzzing, abuse and leakage tests, fuzz-target coverage, CI job, long runs, findings (task 125) | When adding a route or an input parser, changing a control, or preparing a release |
| [test-results.md](test-results.md) | Results of the security suite per release or recorded run, with date and version (task 125) | Before a release; when a security test fails |
| [hardening.md](hardening.md) | Unprivileged execution, file permissions, USB access, service sandbox, resource limits | When creating files, packaging or accessing devices |

`authentication.md`, `network-security.md` and `hardening.md` are initial versions, completed by
the tasks of milestones M4, M8 and M10.

Related: persistence of secrets in
[../architecture/decisions/ADR-006-persistence.md](../architecture/decisions/ADR-006-persistence.md)
and [ADR-015](../architecture/decisions/ADR-015-credential-storage.md);
dependency audit in [../development/testing.md](../development/testing.md).
