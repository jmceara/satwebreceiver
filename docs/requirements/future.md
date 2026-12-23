# Requirements — future features

The architecture must **allow** these items to be added later. They are **not** implemented in
advance; each one enters the roadmap by decision of the project owner.

- GOES GRB, GK-2A, NOAA HRPT, and other weather satellites. Meteor LRPT is no longer
  future: implemented by epic 182 (completed 2026-11-25), not yet validated on a real pass.
  HimawariCast is implemented (epic 178), never received: its validation is task 375.
- Integration with antenna rotators; automatic tracking.
- Configurable alerts.
- Geospatial processing; map overlay.
- Advanced temporal animations (uniform enhancement chain, reprojected or overlaid frames) and
  temporal comparison. The basic loop of a product over a day and its export are no longer future:
  they are planned for 0.3 and 0.6 (tasks 221, 222; owner decision of 2026-11-14).
- Derived weather products.
- Data export; integration with external tools.
- Public API for third-party applications.
- Management of multiple stations.

Each item is planned as a post-1.0 epic in Phase 16, milestone M12
(../../tasks/milestones/m12-post-1-0-epics.md), together with the protocols
listed in [plugins-satellites.md](plugins-satellites.md) that are not part of version 1.0 (GOES
GVAR, NOAA APT, other LRIT/HRIT systems) and with external plugin loading.

When designing a contract, check whether it prevents any of these items; if it does, record it in
the task and adjust the contract, without implementing the feature.
