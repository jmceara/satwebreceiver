# Documentation — general index

Entry point of the documentation. Open the section index and, from it, only the document you need.
Writing rules: [development/documentation.md](development/documentation.md).

| Section | Content | Consult when |
|---|---|---|
| [requirements/](requirements/INDEX.md) | Functional requirements by area (what the system must do) | Before designing or implementing a module |
| [architecture/](architecture/INDEX.md) | Overview, modules, data flow and decisions (ADRs) | When creating or changing modules, contracts or flow |
| [development/](development/INDEX.md) | Standards, testing, documentation, roadmap | In every code task; when planning batches |
| [frontend/](frontend/INDEX.md) | Visual identity, components, navigation, dashboard styles and menu variants | In every interface task |
| [security/](security/INDEX.md) | Mandatory security controls | When exposing an API, handling files, credentials or network |
| [compliance/](compliance/INDEX.md) | Licenses and reuse of third-party code | Before adding a dependency or porting code |
| [hardware/](hardware/INDEX.md) | SDR receivers and their particularities | When working on the SDR-HAL and the drivers |
| [protocols/](protocols/INDEX.md) | Transmission protocols (GOES HRIT, LRIT, EMWIN, Meteor LRPT…) | When working on demodulation and decoding |
| [modules/](modules/INDEX.md) | Specific documentation of each implemented module | When changing an existing module |
| [operations/](operations/INDEX.md) | Installation, configuration, backup, diagnostics | When changing installation or operation |
| [user-guide/](user-guide/INDEX.md) | Instructions for the operator, no programming | When changing something visible to the operator |
| [releases/](releases/INDEX.md) | Release notes of each published version | Before making or installing a version |
| [SCREENSHOTS.md](SCREENSHOTS.md) | Screenshots of every screen, desktop and phone | When presenting the project |

Related: `requirements/` says **what**; `architecture/` says **how it is organized**; `modules/` says
**how each part was built**; `user-guide/` says **how it is used**.
