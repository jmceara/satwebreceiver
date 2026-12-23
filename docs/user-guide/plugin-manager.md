# Plugin Manager

The **Plugin Manager** (menu *Processing*) shows the protocol plugins of this version. A plugin teaches the
application one transmission protocol (for example GOES HRIT): which satellites use it, what receiver it
needs, which processing chains (pipelines) it offers and what it produces.

Plugins are part of the application. They are not downloaded, installed or removed from this screen: a new
version of the application brings new plugins.

## What you see

- **Registered plugins.** One card per plugin with its name, protocol, version and state. The line under
  the title gives the plugin contract version of this application.
- **Details.** Choose a plugin to see everything it declares:
  - *Version*, *Protocol*, *Supported satellites*, *Capabilities* and *Output formats*;
  - *Hardware requirements*: the lowest sample rate and bandwidth your receiver must offer, and the
    platforms the plugin runs on;
  - *Dependencies*: other plugins it needs;
  - *Compatibility*: the contract versions it was written for, and the platforms on which it was tested.
    *Not validated on any platform yet* means exactly that;
  - *Configuration parameters*: each setting with its type and limits, unit and default, and whether it can
    change while running or needs a restart;
  - *Available pipelines*: the processing chains, stage by stage.

## States

| State | Meaning |
|---|---|
| `Available` | The plugin is valid and ready. |
| `Running` | One of its pipelines is processing a signal. |
| `Error` | The plugin cannot be used. The reasons say why, for example *A mandatory field is missing* with the field name, or *A plugin it needs is not available*. |
| `Unsupported` | The plugin is valid but does not run on this computer's platform. |

Each reason also shows a technical text in English, useful when you report the problem.

## The plugins of this version

**GOES-R HRIT** (`goes-hrit`): the HRIT/EMWIN broadcast of GOES-16, GOES-18 and GOES-19. Its capabilities list
what it does today; image, text and DCS processing are not listed because they do not exist yet (those files
are stored as received). How to use it: [GOES HRIT reception](goes-hrit-reception.md).

**Meteor-M LRPT** (`meteor-lrpt`): the pictures of the polar satellites Meteor-M N2-3 and N2-4. How to use it and
what is not verified: [Meteor-M LRPT reception](meteor-lrpt.md).

**HimawariCast** (`himawaricast`): the Himawari images relayed in C band over Asia, Oceania and the Pacific. Never
tested on the real signal: [HimawariCast reception](himawaricast.md).

## When the list is empty

*No plugins are included in this version* appears only in a build without any plugin; the screen never shows
an example plugin in their place.
