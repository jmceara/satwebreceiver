# Requirements — plugins and satellites

## Objective

Add support for new satellites without rewriting the core. Each protocol or transmission family
has a specialized plugin or module.

## Strategy

- Start with internal plugins, compiled together with the application.
- Versioned interfaces, preparing for the future possibility of external plugins.
- Do not implement dynamic library loading before a real need exists.

## Required information for each plugin

Identifier, name, version, description, protocol, supported satellites, capabilities, hardware
requirements, configuration parameters, available pipelines, output formats, dependencies, and
compatibility.

## Planned satellites and protocols (progressive implementation)

GOES-R HRIT (first), GOES GRB, GOES GVAR, HimawariCast, GK-2A, NOAA APT, NOAA HRPT, Meteor LRPT,
and other LRIT/HRIT systems. The list is not limiting: the architecture allows new protocols and
formats.

## Satellite profiles

- Satellite characteristics are separated from protocol characteristics: the same protocol can be
  used by different satellites.
- Each profile has its own versioned parameters.
- Operational information, frequencies, and transmission characteristics are verified against
  reliable, up-to-date technical sources, with source and date recorded in the profile.

## Pipeline Engine

Modular, protocol-independent infrastructure: pipeline architecture, processing contracts, stage
management, execution control, states, error handling, metrics, and management interface
(Phase 7).
