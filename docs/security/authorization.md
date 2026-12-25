# Authorization

Who may use each endpoint, WebSocket channel and menu item (task 117). Users, roles and sessions:
[authentication.md](authentication.md). Code: `swr-auth::permission` (catalog, role table, decision
function) and `swr-api::authorization` (route declarations, enforcement layer).

## Rules

- **Permissions, never role names.** Code asks the single decision function
  `swr_auth::authorize(subject, permission)`; the role → permission table is one table in
  `swr-auth`.
- **Deny by default.** Routes are registered only through `swr_api::Routes`, which takes the access
  of every method and path: a permission, `authenticated` (any signed-in user) or `public` with a
  documented reason. A matched route without a declaration is refused with `403 auth.forbidden`,
  whatever the authentication state (test
  `a_route_without_a_declaration_is_refused_even_without_authentication`). A WebSocket channel
  cannot be defined without its permission (`ChannelSpec::new` takes it).
- **Errors.** No valid session → `401 auth.not_authenticated`. Signed in without the permission →
  `403 auth.forbidden` (class `not_permitted`). An unknown API path or a method a route does not
  have needs a session before it answers `404`/`405`, so neither error reveals whether a resource
  exists.
- **Authentication not active** (no enabled administrator yet): the subject is *unrestricted* and
  every permission is granted, for every client that can reach the port
  ([ADR-031](../architecture/decisions/ADR-031-open-network-access-by-default.md),
  [authentication.md](authentication.md#first-access)). This lives in the decision function
  (`Subject::Unrestricted`), nowhere else. The administration resources of task 173 are the one
  exception: they answer `409 auth.setup_required` until the first administrator exists, so the
  first-access code cannot be bypassed.
- **Password change required** (task 173). A signed-in user whose password an administrator set may
  only change it (`PUT /api/v1/auth/password`), sign out and read the session answer; every other
  request, the WebSocket handshake included, is refused with `403 auth.password_change_required`
  (class `not_permitted`). The interface shows only the change screen.
- **Interface.** The session answer (`GET /api/v1/auth/session`) carries `permissions`: every name
  while authentication is not active, none without a session, the role's otherwise. The menu hides
  items (and empty groups) without permission; a route opened directly shows the *No permission*
  state; controls for operations the user cannot perform are not rendered. This is convenience
  only: the backend always enforces.
- **Security log.** Each refusal is logged in the `Security` category with user, permission and
  `METHOD path` or `channel <name>`: at most 20 per 60 s; the rest are counted and reported in one
  entry when the next window starts. An undeclared route is logged as an error.
- **Cost.** A check is a hash lookup and one bit test; WebSocket permissions are checked at
  subscription, never per message.
- **Contract.** Changing a route's or channel's access is an API contract change: update this
  table in the same change. The test `the_documented_route_table_matches_the_router` fails when the
  table and the router differ.

## Permissions

| Permission | Module | Lowest role |
|---|---|---|
| `dashboard.view` | Dashboard | viewer |
| `sdr.view` | SDR | viewer |
| `sdr.control` | SDR (connect, settings, probe, rescan, recordings) | operator |
| `spectrum.view` | Spectrum | viewer |
| `spectrum.control` | Spectrum (analyzer settings, signal quality) | operator |
| `antenna.view` | Antenna | viewer |
| `antenna.manage` | Antenna (alignment log) | operator |
| `satellites.view` | Satellites | viewer |
| `satellites.manage` | Satellites (selection, orbital elements) | operator |
| `plugins.view` | Plugins | viewer |
| `pipelines.view` | Pipelines | viewer |
| `pipelines.control` | Pipelines (start, stop, parameters) | operator |
| `images.view` | Images | viewer |
| `images.process` | Images (enhancement, compositions, tables, derived products) | operator |
| `images.export` | Images (downloads, animation export) — file export | operator |
| `receptions.view` | Reception History | viewer |
| `monitor.view` | System Monitor | viewer |
| `alerts.view` | Alerts (rules, history, active count, `alerts.events`; task 315) | viewer |
| `alerts.acknowledge` | Alerts (acknowledgment) | operator |
| `alerts.manage` | Alerts (delivery channels: status, test and secret, task 318; their settings and the rules change with `config.change`) | admin |
| `logs.view` | Logs | operator |
| `logs.security` | Logs of the `Security` category | admin |
| `config.view` | Configuration | operator |
| `config.change` | Configuration change | admin |
| `system.restart` | Application restart | admin |
| `storage.manage` | Retention policies, re-indexing | admin |
| `retention.run` | Retention execution | admin |
| `backup.manage` | Backup and restore (task 030) | admin |
| `administration.view` | Administration | admin |
| `users.manage` | User administration (task 173) | admin |

## Roles

Each role has every permission of the lower roles.

| Role | Permissions |
|---|---|
| `viewer` | `dashboard.view`, `sdr.view`, `spectrum.view`, `antenna.view`, `satellites.view`, `plugins.view`, `pipelines.view`, `images.view`, `receptions.view`, `monitor.view`, `alerts.view` |
| `operator` | viewer + `sdr.control`, `spectrum.control`, `antenna.manage`, `satellites.manage`, `pipelines.control`, `images.process`, `images.export`, `alerts.acknowledge`, `logs.view`, `config.view` |
| `admin` | every permission |

Configuration changes are `admin` only in this version: the configuration endpoint changes whole
sections, network and storage paths among them. Operators change reception through the SDR,
pipeline and satellite endpoints.

## Scopes of API tokens

Decided in [ADR-041](../architecture/decisions/ADR-041-public-api.md) (decision 4); the catalog and the check are in `swr-auth` (task 361), the request rules in `swr-api` (task 362: below), the routes are task 364 (below). A token holds
scopes, not permissions. Scopes are a catalog of their own, outside `PermissionSet`, which stays at 30 of its 32 bits. A request needs the scope
of the route **and** its permission in the present role of the owner. `authorize` refuses a token for every permission, so no route
or channel of `/api/v1` accepts one. No scope controls the station.

| Scope | Permission | Opens |
|---|---|---|
| `status:read` | `dashboard.view` | Status |
| `satellites:read` | `satellites.view` | Satellites |
| `receptions:read` | `receptions.view` | Receptions and their events |
| `products:read` | `images.view` | Products, thumbnails, previews and their events |
| `products:download` | `images.export` | Stored file of a product |
| `quality:read` | `receptions.view` | Reception quality history |
| `alerts:read` | `alerts.view` | Alerts and their events |

Tokens are listed with `administration.view` and created or revoked with `users.manage`.

**Where a token is accepted (task 362).** Only on routes declared with `Routes::get_external`, which are `GET` and under
`/api/external/` (deny by default: the builder refuses any other combination). There the session cookie is not read and the token's
scope is checked against the route (`403 auth.scope_missing`, naming the scope, also when the owner's present role lost the permission).
Everywhere else under `/api/`, a Bearer value starting with `swrt_` is `403 auth.token_not_accepted`, valid or not, also beside a valid
session, so the administration and configuration routes, the WebSocket and the public routes cannot be used to test tokens. Other
`Authorization` values are ignored there. [Request pipeline](../modules/swr-api.md#bearer-authentication).

### Routes of the external API (tasks 364 and 365)

Declared in `external_routes()` (`crates/swr-api/src/external/`), not in `api_routes()`: the suites that walk the routes of the interface
(roles matrix, REST checks, leakage and fuzz suites) apply to routes a session opens, and these take a token. The tests of
`tests/external_api.rs` walk this list instead and fail when it differs from the table below. Every route is a `GET` and lives under
`/api/external/v1`; "heavy" is the rate class of the downloads ([ADR-041](../architecture/decisions/ADR-041-public-api.md) decision 7).
Field lists are in [swr-api.md](../modules/swr-api.md#external-api-task-364).

| Route (`GET`) | Scope | Class |
|---|---|---|
| `/api/external/v1/token` | `any` | read |
| `/api/external/v1/status` | `status:read` | read |
| `/api/external/v1/satellites` | `satellites:read` | read |
| `/api/external/v1/satellites/{id}` | `satellites:read` | read |
| `/api/external/v1/receptions` | `receptions:read` | read |
| `/api/external/v1/receptions/{id}` | `receptions:read` | read |
| `/api/external/v1/products` | `products:read` | read |
| `/api/external/v1/products/latest` | `products:read` | read |
| `/api/external/v1/products/{id}` | `products:read` | read |
| `/api/external/v1/products/{id}/thumbnail` | `products:read` | read |
| `/api/external/v1/products/{id}/preview` | `products:read` | read |
| `/api/external/v1/products/{id}/download` | `products:download` | heavy |
| `/api/external/v1/quality/measurements` | `quality:read` | read |
| `/api/external/v1/quality/series` | `quality:read` | read |
| `/api/external/v1/alerts` | `alerts:read` | read |
| `/api/external/v1/alerts/{id}` | `alerts:read` | read |
| `/api/external/v1/events` | `any` | read |

## Public allow-list

| Route | Reason |
|---|---|
| Interface files and client routes (paths outside `/api/`) | The sign-in screen must load |
| `GET /api/v1/system/info` | Name, version and state for the sign-in and first-access screens; nothing sensitive |
| `GET /api/v1/system/certificate` | The public certificate fingerprints of the native HTTPS (task 124); every client that connects receives the certificate |
| `GET /api/v1/system/certificate/authority` | The public certificate of the station's own authority, which a device must install before it can trust the station (task 124) |
| `GET /api/v1/auth/session` | Whether authentication is active and who is signed in |
| `GET /api/v1/preferences/ui` | The five administrator defaults of the interface (dashboard style, preset, theme, density, menu variant) for the sign-in screen (task 407); the document of a user is returned only with that user's session, never another one's |
| `POST /api/v1/auth/setup` | Creates the first administrator while none exists; from loopback or with the one-time setup code |
| `POST /api/v1/auth/sign-in` | Creates the session |
| `POST /api/v1/auth/sign-out` | Ends the session of the request's own cookie |
| `GET /api/v1/public/gallery`, `/latest`, `/products`, `/products/{id}` and its `/thumbnail`, `/preview`, `/image`, `/tiles`, `/tiles/{z}/{x}/{y}`, `/overlay`, `/pixel`, `/values`, `/download`, `/animation`, and `POST /api/v1/public/gallery/search` (task 393: a bounded composite filter over the published set only; the same `404` while the gallery is off, `heavy` rate class) | The public gallery ([ADR-036](../architecture/decisions/ADR-036-public-gallery-anonymous-access.md), task 274): read-only, `404 public.not_found` while `images.publicGallery.enabled` is off, and only the products the administrator selected; everything else answers the same `404`. While a watermark covers the public gallery (task 397) the gate adds a rule: a product whose marked file of the current mark is not ready is the same `404` on every route and is left out of every listing, search and `latest`; the original file is never a source of any public answer |

## Channels

The handshake `GET /api/v1/ws` needs a session (`authenticated`); each subscription is checked
against the channel's permission and refused with an `error` message `auth.forbidden`, class
`not_permitted`.

| Channel | Permission |
|---|---|
| `system.status` | `dashboard.view` |
| `monitor.snapshot` | `monitor.view` |
| `pipelines.state` | `pipelines.view` |
| `pipelines.constellation` | `pipelines.view` |
| `pipelines.chain` | `pipelines.view` |
| `sdr.devices` | `sdr.view` |
| `sdr.status` | `sdr.view` |
| `spectrum.frames` | `spectrum.view` |
| `products.indexed` | `images.view` |
| `receptions.history` | `receptions.view` |
| `animation.export` | `images.export` |
| `logs.entries` | `logs.view` (the `Security` category also needs `logs.security`) |
| `alerts.events` | `alerts.view` |

## Menu

| Module | Permission |
|---|---|
| Dashboard | `dashboard.view` |
| SDR Manager | `sdr.view` |
| Spectrum Analyzer, Waterfall | `spectrum.view` |
| Antenna Alignment | `antenna.view` |
| Reception History, Reception Quality | `receptions.view` |
| Alerts | `alerts.view` |
| Satellite Manager | `satellites.view` |
| Plugin Manager | `plugins.view` |
| Pipeline Manager | `pipelines.view` |
| Latest Images, Image Gallery, Image Viewer, Image Comparison, Image Animation, Product Catalog | `images.view` |
| Image Enhancement | `images.process` |
| System Monitor | `monitor.view` |
| Logs | `logs.view` |
| Configuration | `config.view` |
| Administration | `administration.view` (the first-access form is the same page, shown while no administrator exists) |
| Account page (`/account`) | none: every signed-in user has one; reached from the account item of the menu footer |

## Routes

Generated from `swr_api::api_routes()`; `{name}` is a path parameter.

| Method | Path | Access |
|---|---|---|
| `GET` | `/api/v1/system/info` | `public` |
| `GET` | `/api/v1/system/certificate` | `public` |
| `GET` | `/api/v1/system/certificate/authority` | `public` |
| `GET` | `/api/v1/auth/session` | `public` |
| `GET` | `/api/v1/preferences/ui` | `public` |
| `PUT` | `/api/v1/preferences/ui` | `authenticated` |
| `POST` | `/api/v1/auth/setup` | `public` |
| `POST` | `/api/v1/auth/sign-in` | `public` |
| `POST` | `/api/v1/auth/sign-out` | `public` |
| `PUT` | `/api/v1/auth/password` | `authenticated` |
| `POST` | `/api/v1/auth/sign-out-everywhere` | `authenticated` |
| `GET` | `/api/v1/users` | `administration.view` |
| `POST` | `/api/v1/users` | `users.manage` |
| `PUT` | `/api/v1/users/{id}/role` | `users.manage` |
| `PUT` | `/api/v1/users/{id}/enabled` | `users.manage` |
| `PUT` | `/api/v1/users/{id}/password` | `users.manage` |
| `DELETE` | `/api/v1/users/{id}` | `users.manage` |
| `DELETE` | `/api/v1/users/{id}/sessions` | `users.manage` |
| `GET` | `/api/v1/sessions` | `administration.view` |
| `DELETE` | `/api/v1/sessions` | `users.manage` |
| `DELETE` | `/api/v1/sessions/{id}` | `users.manage` |
| `GET` | `/api/v1/system/platform` | `monitor.view` |
| `GET` | `/api/v1/system/recovery` | `dashboard.view` |
| `POST` | `/api/v1/system/recovery/{id}/acknowledge` | `pipelines.control` |
| `GET` | `/api/v1/monitor/snapshot` | `monitor.view` |
| `GET` | `/api/v1/monitor/history/{name}` | `monitor.view` |
| `GET` | `/api/v1/metrics/series` | `monitor.view` |
| `GET` | `/api/v1/metrics/history` | `monitor.view` |
| `GET` | `/api/v1/storage/status` | `monitor.view` |
| `GET` | `/api/v1/logs` | `logs.view` |
| `GET` | `/api/v1/logs/export` | `logs.view` |
| `GET` | `/api/v1/logs/bundle` | `logs.view` |
| `POST` | `/api/v1/logs/frontend` | `authenticated` |
| `GET` | `/api/v1/config` | `config.view` |
| `GET` | `/api/v1/config/schema` | `config.view` |
| `POST` | `/api/v1/config/validate` | `config.view` |
| `PUT` | `/api/v1/config/sections/{section}` | `config.change` |
| `GET` | `/api/v1/system/restart` | `config.view` |
| `POST` | `/api/v1/system/restart` | `system.restart` |
| `GET` | `/api/v1/satellites` | `satellites.view` |
| `GET` | `/api/v1/satellites/{id}` | `satellites.view` |
| `PUT` | `/api/v1/satellites/selection/{pipeline}` | `satellites.manage` |
| `GET` | `/api/v1/antenna/orbital` | `satellites.view` |
| `POST` | `/api/v1/antenna/orbital/refresh` | `satellites.manage` |
| `GET` | `/api/v1/antenna/magnetic-model` | `satellites.view` |
| `POST` | `/api/v1/antenna/magnetic-model/update` | `satellites.manage` |
| `POST` | `/api/v1/antenna/orbital/upload` | `satellites.manage` |
| `GET` | `/api/v1/antenna/orbital/{noradId}` | `satellites.view` |
| `DELETE` | `/api/v1/antenna/orbital/{noradId}` | `satellites.manage` |
| `GET` | `/api/v1/antenna/orbital/{noradId}/position` | `satellites.view` |
| `GET` | `/api/v1/pipelines` | `pipelines.view` |
| `GET` | `/api/v1/pipelines/{name}` | `pipelines.view` |
| `GET` | `/api/v1/pipelines/{name}/chain` | `pipelines.view` |
| `POST` | `/api/v1/pipelines/{name}/start` | `pipelines.control` |
| `POST` | `/api/v1/pipelines/{name}/stop` | `pipelines.control` |
| `POST` | `/api/v1/pipelines/{name}/restart` | `pipelines.control` |
| `PUT` | `/api/v1/pipelines/{name}/parameters` | `pipelines.control` |
| `GET` | `/api/v1/plugins` | `plugins.view` |
| `GET` | `/api/v1/plugins/{id}` | `plugins.view` |
| `GET` | `/api/v1/sdr/devices` | `sdr.view` |
| `POST` | `/api/v1/sdr/devices/rescan` | `sdr.control` |
| `GET` | `/api/v1/sdr/devices/{id}/capabilities` | `sdr.view` |
| `POST` | `/api/v1/sdr/devices/{id}/probe` | `sdr.control` |
| `POST` | `/api/v1/sdr/remote-sources/{id}/test` | `config.change` |
| `GET` | `/api/v1/sdr/devices/{id}` | `sdr.view` |
| `GET` | `/api/v1/sdr/devices/{id}/status` | `sdr.view` |
| `POST` | `/api/v1/sdr/devices/{id}/connect` | `sdr.control` |
| `POST` | `/api/v1/sdr/devices/{id}/disconnect` | `sdr.control` |
| `PUT` | `/api/v1/sdr/devices/{id}/settings` | `sdr.control` |
| `GET` | `/api/v1/sdr/devices/{id}/spectrum` | `spectrum.view` |
| `PUT` | `/api/v1/sdr/devices/{id}/spectrum` | `spectrum.control` |
| `GET` | `/api/v1/sdr/devices/{id}/signal-quality` | `spectrum.view` |
| `PUT` | `/api/v1/sdr/devices/{id}/signal-quality` | `spectrum.control` |
| `DELETE` | `/api/v1/sdr/devices/{id}/signal-quality` | `spectrum.control` |
| `GET` | `/api/v1/recordings` | `receptions.view` |
| `POST` | `/api/v1/recordings` | `sdr.control` |
| `POST` | `/api/v1/recordings/{id}/stop` | `sdr.control` |
| `GET` | `/api/v1/antenna/alignment/signal` | `antenna.view` |
| `GET` | `/api/v1/antenna/alignment/log` | `antenna.view` |
| `POST` | `/api/v1/antenna/alignment/log` | `antenna.manage` |
| `DELETE` | `/api/v1/antenna/alignment/log/{id}` | `antenna.manage` |
| `GET` | `/api/v1/antenna/alignment/assistant` | `antenna.view` |
| `PUT` | `/api/v1/antenna/alignment/assistant` | `antenna.manage` |
| `DELETE` | `/api/v1/antenna/alignment/assistant` | `antenna.manage` |
| `GET` | `/api/v1/antenna/pointing` | `antenna.view` |
| `GET` | `/api/v1/antenna/satellites` | `antenna.view` |
| `GET` | `/api/v1/antenna/alignment/phone` | `antenna.view` |
| `POST` | `/api/v1/antenna/alignment/phone` | `antenna.view` |
| `GET` | `/api/v1/antenna/passes` | `antenna.view` |
| `GET` | `/api/v1/quality/measurements` | `receptions.view` |
| `GET` | `/api/v1/quality/series` | `receptions.view` |
| `GET` | `/api/v1/alerts` | `alerts.view` |
| `GET` | `/api/v1/alerts/rules` | `alerts.view` |
| `GET` | `/api/v1/alerts/count` | `alerts.view` |
| `GET` | `/api/v1/alerts/{id}` | `alerts.view` |
| `POST` | `/api/v1/alerts/{id}/acknowledge` | `alerts.acknowledge` |
| `GET` | `/api/v1/alerts/channels` | `alerts.manage` |
| `POST` | `/api/v1/alerts/channels/{channel}/test` | `alerts.manage` |
| `PUT` | `/api/v1/alerts/channels/{channel}/secret` | `alerts.manage` |
| `DELETE` | `/api/v1/alerts/channels/{channel}/secret` | `alerts.manage` |
| `GET` | `/api/v1/receptions` | `receptions.view` |
| `GET` | `/api/v1/receptions/export` | `receptions.view` |
| `GET` | `/api/v1/receptions/facets` | `receptions.view` |
| `GET` | `/api/v1/receptions/setting-changes` | `receptions.view` |
| `GET` | `/api/v1/receptions/{id}` | `receptions.view` |
| `GET` | `/api/v1/receptions/{id}/products` | `receptions.view` |
| `GET` | `/api/v1/receptions/{id}/validation-report` | `receptions.view` |
| `GET` | `/api/v1/text-search/catalog` | `receptions.view` |
| `POST` | `/api/v1/text-search/query` | `receptions.view` |
| `POST` | `/api/v1/text-search/export` | `images.export` |
| `GET` | `/api/v1/text-search/filters` | `receptions.view` |
| `POST` | `/api/v1/text-search/filters` | `receptions.view` |
| `GET` | `/api/v1/text-search/filters/{id}` | `receptions.view` |
| `PUT` | `/api/v1/text-search/filters/{id}` | `receptions.view` |
| `DELETE` | `/api/v1/text-search/filters/{id}` | `receptions.view` |
| `GET` | `/api/v1/text-search/{source}/{id}` | `receptions.view` |
| `GET` | `/api/v1/storage/retention` | `config.view` |
| `PUT` | `/api/v1/storage/retention/policies/{id}` | `storage.manage` |
| `DELETE` | `/api/v1/storage/retention/policies/{id}` | `storage.manage` |
| `GET` | `/api/v1/storage/retention/policies/{id}/preview` | `config.view` |
| `POST` | `/api/v1/storage/retention/policies/{id}/enable` | `storage.manage` |
| `POST` | `/api/v1/storage/retention/policies/{id}/disable` | `storage.manage` |
| `GET` | `/api/v1/backups` | `config.view` |
| `POST` | `/api/v1/backups` | `backup.manage` |
| `DELETE` | `/api/v1/backups/{id}` | `backup.manage` |
| `GET` | `/api/v1/backups/{id}/download` | `backup.manage` |
| `POST` | `/api/v1/backups/{id}/verify` | `backup.manage` |
| `POST` | `/api/v1/backups/{id}/restore` | `backup.manage` |
| `POST` | `/api/v1/backups/upload/verify` | `backup.manage` |
| `POST` | `/api/v1/backups/upload/restore` | `backup.manage` |
| `POST` | `/api/v1/storage/retention/policies/{id}/run` | `retention.run` |
| `GET` | `/api/v1/storage/retention/runs` | `config.view` |
| `GET` | `/api/v1/storage/retention/product-types` | `config.view` |
| `POST` | `/api/v1/animations/exports` | `images.export` |
| `POST` | `/api/v1/animations/compositions` | `images.export` |
| `GET` | `/api/v1/animations/exports/{id}` | `images.export` |
| `DELETE` | `/api/v1/animations/exports/{id}` | `images.export` |
| `GET` | `/api/v1/animations/capabilities` | `images.view` |
| `POST` | `/api/v1/images/watermark/preview` | `config.change` |
| `POST` | `/api/v1/images/watermark/logo` | `config.change` |
| `GET` | `/api/v1/images/watermark/logo/{name}` | `config.view` |
| `GET` | `/api/v1/images/watermark/status` | `config.view` |
| `POST` | `/api/v1/images/watermark/regenerate` | `config.change` |
| `POST` | `/api/v1/images/watermark/cancel` | `config.change` |
| `GET` | `/api/v1/images/enhanced-products` | `images.view` |
| `PUT` | `/api/v1/images/enhanced-products/enabled` | `images.process` |
| `PUT` | `/api/v1/images/enhanced-products/rules/{id}` | `images.process` |
| `DELETE` | `/api/v1/images/enhanced-products/rules/{id}` | `images.process` |
| `POST` | `/api/v1/images/enhanced-products/reset` | `images.process` |
| `POST` | `/api/v1/images/enhanced-products/add-missing` | `images.process` |
| `POST` | `/api/v1/images/enhanced-products/preview` | `images.process` |
| `GET` | `/api/v1/images/enhanced-products/rules/{id}/backfill` | `images.view` |
| `POST` | `/api/v1/images/enhanced-products/rules/{id}/backfill` | `images.process` |
| `DELETE` | `/api/v1/images/enhanced-products/backfill` | `images.process` |
| `GET` | `/api/v1/catalog` | `images.view` |
| `GET` | `/api/v1/products` | `images.view` |
| `GET` | `/api/v1/products/status` | `images.view` |
| `GET` | `/api/v1/products/latest` | `images.view` |
| `GET` | `/api/v1/products/series` | `images.view` |
| `GET` | `/api/v1/products/facets` | `images.view` |
| `GET` | `/api/v1/products/reindex` | `images.view` |
| `POST` | `/api/v1/products/reindex` | `storage.manage` |
| `POST` | `/api/v1/products/reindex/cancel` | `storage.manage` |
| `GET` | `/api/v1/products/{id}` | `images.view` |
| `DELETE` | `/api/v1/products/{id}` | `storage.manage` |
| `GET` | `/api/v1/products/{id}/neighbors` | `images.view` |
| `GET` | `/api/v1/products/{id}/metadata` | `images.view` |
| `GET` | `/api/v1/products/{id}/coverage` | `images.view` |
| `GET` | `/api/v1/products/{id}/pixel` | `images.view` |
| `GET` | `/api/v1/image-operations` | `images.view` |
| `GET` | `/api/v1/image-tables` | `images.view` |
| `POST` | `/api/v1/image-tables` | `images.process` |
| `DELETE` | `/api/v1/image-tables/{id}` | `images.process` |
| `GET` | `/api/v1/image-tables-2d` | `images.view` |
| `POST` | `/api/v1/image-tables-2d` | `images.process` |
| `DELETE` | `/api/v1/image-tables-2d/{id}` | `images.process` |
| `GET` | `/api/v1/products/{id}/enhancements` | `images.view` |
| `POST` | `/api/v1/products/{id}/enhancements` | `images.process` |
| `DELETE` | `/api/v1/products/{id}/enhancements/{version}` | `images.process` |
| `GET` | `/api/v1/products/{id}/processing` | `images.view` |
| `GET` | `/api/v1/products/{id}/processing/{version}` | `images.view` |
| `POST` | `/api/v1/products/{id}/processing/{version}/reapply` | `images.process` |
| `POST` | `/api/v1/products/{id}/enhancements/preview` | `images.process` |
| `POST` | `/api/v1/products/{id}/enhancements/histogram` | `images.process` |
| `POST` | `/api/v1/products/{id}/enhancements/legend` | `images.process` |
| `GET` | `/api/v1/products/{id}/enhancements/{version}/image` | `images.view` |
| `GET` | `/api/v1/image-compositions` | `images.view` |
| `GET` | `/api/v1/products/{id}/scan-siblings` | `images.view` |
| `POST` | `/api/v1/compositions/resolve` | `images.process` |
| `POST` | `/api/v1/compositions/preview` | `images.process` |
| `POST` | `/api/v1/compositions` | `images.process` |
| `GET` | `/api/v1/composition-recipes` | `images.view` |
| `GET` | `/api/v1/composition-recipes/{id}` | `images.view` |
| `PUT` | `/api/v1/composition-recipes/{id}` | `images.process` |
| `DELETE` | `/api/v1/composition-recipes/{id}` | `images.process` |
| `GET` | `/api/v1/image-composites` | `images.view` |
| `POST` | `/api/v1/composites/resolve` | `images.process` |
| `POST` | `/api/v1/composites/preview` | `images.process` |
| `POST` | `/api/v1/composites` | `images.process` |
| `GET` | `/api/v1/products/{id}/overlay` | `images.view` |
| `GET` | `/api/v1/products/{id}/exports` | `images.export` |
| `GET` | `/api/v1/products/{id}/download` | `images.export` |
| `GET` | `/api/v1/products/{id}/exports/{version}/download` | `images.export` |
| `GET` | `/api/v1/products/{id}/history` | `images.view` |
| `GET` | `/api/v1/products/{id}/image` | `images.view` |
| `GET` | `/api/v1/products/{id}/thumbnail` | `images.view` |
| `GET` | `/api/v1/products/{id}/preview` | `images.view` |
| `GET` | `/api/v1/products/{id}/tiles` | `images.view` |
| `GET` | `/api/v1/products/{id}/tiles/{z}/{x}/{y}` | `images.view` |
| `GET` | `/api/v1/public/gallery` | `public` |
| `GET` | `/api/v1/public/gallery/latest` | `public` |
| `GET` | `/api/v1/public/gallery/products` | `public` |
| `GET` | `/api/v1/public/gallery/products/{id}` | `public` |
| `GET` | `/api/v1/public/gallery/products/{id}/thumbnail` | `public` |
| `GET` | `/api/v1/public/gallery/products/{id}/preview` | `public` |
| `GET` | `/api/v1/public/gallery/products/{id}/image` | `public` |
| `GET` | `/api/v1/public/gallery/products/{id}/tiles` | `public` |
| `GET` | `/api/v1/public/gallery/products/{id}/tiles/{z}/{x}/{y}` | `public` |
| `GET` | `/api/v1/public/gallery/products/{id}/overlay` | `public` |
| `GET` | `/api/v1/public/gallery/products/{id}/pixel` | `public` |
| `GET` | `/api/v1/public/gallery/products/{id}/values` | `public` |
| `GET` | `/api/v1/public/gallery/products/{id}/download` | `public` |
| `GET` | `/api/v1/public/gallery/products/{id}/animation` | `public` |
| `POST` | `/api/v1/public/gallery/search` | `public` |
| `GET` | `/api/v1/ws` | `authenticated` |
