# User guide — index

Instructions for the station operator, written for those who do not program.

Each document is created when the corresponding feature becomes available in the interface.

Available:

| Document | Purpose |
|---|---|
| [getting-started.md](getting-started.md) | Starting the application and opening the interface |
| [simple-mode.md](simple-mode.md) | The Simple mode, what a new viewer sees: the first steps, pointing the antenna with the phone, the pictures, and what to do when something is wrong |
| [dashboard.md](dashboard.md) | How to read the Dashboard |
| [menu.md](menu.md) | The menu on a computer, a tablet and a phone: search everything, pinned and recent pages, the Simple and Advanced modes, the account |
| [alerts.md](alerts.md) | Alerts: the list and acknowledgment, rules, noise settings, the webhook, Telegram, ntfy and e-mail channels with the test alert, and the behavior under load; Brazilian Portuguese: [alerts.pt-BR.md](alerts.pt-BR.md) |
| [administration.md](administration.md) | Creating the first administrator (from the station, or with the setup code of the log), adding and managing users and roles, resetting passwords, seeing and ending sessions, and the Account page |
| [configuration.md](configuration.md) | Changing the settings of the station in the interface |
| [public-gallery.md](public-gallery.md) | Sharing chosen images, such as the false colour, on a page visitors open without an account: turning it on, choosing the products, what visitors see, publishing it on the internet |
| [watermark.md](watermark.md) | Watermark: where it applies, the text and logo, the visual editor for position and size, how settings changes and backups behave, and what a mark does not protect against |
| [remote-access.md](remote-access.md) | Reaching the station from a phone, another computer or the internet: VPN, SSH tunnel, HTTPS with a generated certificate or your own, how a phone trusts the generated certificate, and a reverse proxy (nginx and HAProxy examples) with the settings it needs |
| [satellite-manager.md](satellite-manager.md) | Satellite profiles, their sources and dates, and selecting the active satellite |
| [plugin-manager.md](plugin-manager.md) | The protocol plugins of this version, their state and what each one declares |
| [pipeline-manager.md](pipeline-manager.md) | The pipeline instances of the station: creating, editing, duplicating and removing receptions, their state, stages, settings and history, and starting, stopping and restarting them |
| [goes-hrit-reception.md](goes-hrit-reception.md) | Receiving GOES-R HRIT: the simple setup (receiver, satellite, products folder), what the states mean and where the products are stored |
| [meteor-lrpt.md](meteor-lrpt.md) | Receiving the Meteor-M polar satellites (LRPT, 137 MHz): what is not verified yet, the antenna and receiver, setting up a reception started and stopped with the passes, the channel images of a pass and the 2 / 2 / 1 colour example |
| [himawaricast.md](himawaricast.md) | Receiving HimawariCast (C band, Asia, Oceania and Pacific only): never tested on the real signal, the dish, LNB and receiver, the frequency after the LNB, what is stored |
| [iq-recording.md](iq-recording.md) | Recording the samples of a receiver to disk: start, stop, limits, the files and what they contain |
| [creating-a-reception.md](creating-a-reception.md) | The advanced mode: creating, editing, duplicating and removing a reception (a pipeline instance) from lists, without typing JSON; Brazilian Portuguese: [creating-a-reception.pt-BR.md](creating-a-reception.pt-BR.md) |
| [spectrum-waterfall.md](spectrum-waterfall.md) | The Spectrum Analyzer: connecting a receiver, reading the live spectrum, tuning, the FFT and display controls, the waterfall, pause and the overload warning (the waterfall follows with task 050) |
| [latest-images.md](latest-images.md) | Latest Images: the newest image of every product of a satellite at a glance, its age, the Stale mark and live updates |
| [image-animation.md](image-animation.md) | Image Animation: the images of one product played as a loop, the range, the speed, the timeline with its gaps, and the keyboard and touch shortcuts |
| [image-gallery.md](image-gallery.md) | The Image Gallery: the received images as thumbnails, the pages, the status and time of each, new-image notice and where the previews are kept |
| [image-enhancement.md](image-enhancement.md) | Image Enhancement: building a chain of operations (invert, crop, rotate, flip, levels), the preview and the comparison with the original, editing a stored product with its map and legend, storing a version, where versions appear (the gallery, type Enhanced) and what a version is not |
| [image-viewer.md](image-viewer.md) | The Image Viewer: opening an image from the gallery, fit to the window, full screen and its keys, the product information, the metadata and history panel, **Edit** of a derived product and what *display rendition* means |
| [retention.md](retention.md) | Retention policies: keeping only recent files, the preview before enabling or running a policy, and the run history |
| [backup-restore.md](backup-restore.md) | Backups: the automatic schedule, making, downloading, verifying, restoring and deleting a backup, and what each message means |
| [product-catalog.md](product-catalog.md) | The Product Catalog: what each channel and product kind is, the counts and times from your images, searching, and where the descriptions come from |
| [logs.md](logs.md) | Logs: following the log live, reading the history of the files, filtering by category and level, searching, exporting and the diagnostic bundle for a support request |
| [reception-history.md](reception-history.md) | Reception History: the receptions the station recorded, how each one ended, its statistics and products, and what an interrupted reception means |
| [text-search.md](text-search.md) | Text Search: searching the received EMWIN bulletins and GOES DCS messages with composite filters, choosing columns, sorting, paging, saved filters, export, and the record view; the buffer note and the credit for the idea |
| [export.md](export.md) | Exporting your data: the reception history as CSV or JSON with the filters in use, the row limit and the headers that state it, the rules of the files and the meaning and unit of every column |
| [reception-quality.md](reception-quality.md) | Reception Quality: the charts of the reception over time, what each one means for the dish pointing and the gain, and which figures the station does not publish |
| [system-monitor.md](system-monitor.md) | System Monitor: the CPU, memory, temperature and storage of the station with their recent history, the degradation level, and what a dash or the estimated mark means |
| [enhanced-products.md](enhanced-products.md) | Enhanced products: the colour images the station makes by itself like Goestools (the master switch, the rules, editing, back-fill, where they appear) |
| [antenna-alignment.md](antenna-alignment.md) | Antenna Alignment: registering the station (latitude, longitude in decimal degrees or degrees, minutes and seconds, altitude, time zone), using the device's location on request, watching the signal while aiming (spectrum estimate, decoder values, trend, history, optional tone), the alignment log, and what the other pages will be |
| [remote-sources.md](remote-sources.md) | Using a receiver connected to another computer (rtl_tcp or SpyServer): adding and testing the source, the estimated bandwidth, what *reconnecting* and *read only* mean, and the security advice. Setting up the server computer: [../operations/remote-receivers.md](../operations/remote-receivers.md) |
| [layout-styles.md](layout-styles.md) | Choosing how the list screens (receivers, satellites, plugins, pipelines, users) are laid out: automatic, list + detail, table + side panel, a page per item or levels; the choice is kept by the browser; what stays the same in every layout |
| [sdr-configuration.md](sdr-configuration.md) | Finding the receivers (Refresh), configuring each one from its capabilities without typing JSON, and the Bias-T safety rules (live control follows with task 160) |

Planned:

| Document | Purpose | Created in |
|---|---|---|
| `getting-started.md` (installation and initial configuration parts) | Installation of packaged versions and initial configuration | Phases 3 and 10 |
| `dashboard.md` (resources, SDR and processing blocks) | The blocks that are `Not Implemented` today | Phases 3, 4 and 7 |
| `sdr-configuration.md` | Detection, the device form, the SDR Manager (connect, disconnect and settings of a receiver) and the Bias-T safety note | Phase 4 (task 160 done) |
| `image-management.md` | Viewing and processing of images (the gallery is in `image-gallery.md`) | Phases 9–10 |
| `administration.md` | Administration and troubleshooting | Phase 12 |

Subjects to cover: [../development/documentation.md](../development/documentation.md#user-documentation).
