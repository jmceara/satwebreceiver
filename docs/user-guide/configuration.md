# Configuration

The **Configuration** page changes the settings of the station from the browser. Every change is
checked by the application before it is saved, and saved safely: if something goes wrong the previous
configuration stays.

**Save** always answers with a notice on the screen: *Configuration saved*, or *Not saved* with the reason. When a field is wrong the page also
moves to it and marks it. Beside the button the page says how many changes are not saved yet; they are lost when you open another section.

## Simple and Advanced mode

The interface has two modes. **Simple**, the default, shows what you need to receive satellite images and
look at them: the menu has the Dashboard, Antenna Alignment (the station and the pointing of the dish, under
*Reception*), Latest Images, Image Gallery, Image Animation, Product Catalog and Configuration, and Configuration has the sections General, Interface, Reception, Storage and Images with their
everyday options. **Advanced** shows every screen, section and option: the SDR and signal tools, the
managers, the system screens, and the fine settings of storage and images.

How the list screens (receivers, satellites, plugins, pipelines, users) are laid out is also chosen in **Configuration → General**, in both modes: see [layout-styles.md](layout-styles.md).

To change it, open **Configuration → General** and turn **Advanced mode** on or off. This is the only
switch. Changing the mode never changes or loses a setting: an option you do not see in the Simple mode
keeps its value and is saved as it is. If the station finds a problem in such an option when you save, the
option appears with the message. The choice is remembered by this browser only; another browser, or
another person, can use the other mode.

A screen of the Advanced mode still opens from its address or from a link (for example `/spectrum-analyzer`)
in the Simple mode. It shows the note **Advanced screen** at the top, with the button **Turn on Advanced
mode**.

## Sections

One entry per section on the left. In the Advanced mode: General, Network, Interface, Security, Reception,
SDR, Satellites, Antenna, Pipelines, Processing, Storage, Database, Images, Monitoring and Plugins. In the
Simple mode: General, Interface, Reception, Storage and Images; the page opens on General. A section whose options
do not exist yet says `Not Implemented`.

**Database** chooses where the station keeps its records (metadata, histories, indexes; never the
settings). The default, *sqlite*, is a file in the data directory and needs nothing else. The server
engines *postgresql* and *mariadb* are listed for a later version: choosing one is refused with *This choice is
not available in this version*. The server fields (host, port, name, user, TLS, CA file, time limit) apply to
those engines only. A change takes effect after a restart and never moves the records already kept.

**Storage** has the switch **Keep only images**, on by default: the station stores the satellite images
(and the images made from them) and nothing else; weather texts, charts, DCS and other files are dropped
as they arrive. Files already stored are not deleted. In the Advanced mode, **Kinds to store** lists the
other kinds with a checkbox each, locked while the switch is on
([goes-hrit-reception.md](goes-hrit-reception.md#4-where-the-products-are)).
Below the form, the **Backups** panel makes, downloads, verifies, restores and deletes backups of the settings and
the database; **Automatic backup interval** sets how often one is made by itself
([backup-restore.md](backup-restore.md)).

**Images** has the switch **Keep only complete images**, off by default: with it on, an image that arrived with segments or
lines missing is discarded instead of being stored filled and marked incomplete. The Advanced mode adds **Least share of segments
received** (1 to 100, default 100) to keep images that are nearly whole. Images already stored are not touched. See
[goes-hrit-reception.md](goes-hrit-reception.md).

The public gallery options are part of the Images form: the page's **Save** stores them with the other options ([public-gallery.md](public-gallery.md)).

**Monitoring** has the **Metrics history** panel (Advanced mode): the switch, the minutes between two writes to the disk, the days kept and **Choose
the measurements to keep**. The station has memory for 96 measurements and measures more than that. While the choice is off it keeps the first ones that appear, and
the panel says which have no history. Turn the choice on to tick the ones you want: the panel counts them against the limit and shows the memory they
take. A chart of a measurement you did not tick stops at that moment; the points it already has stay until they are too old. The choice applies after **Save**,
without a restart.

**Reception** is where you set up a reception: choose the receiver, the satellite and the folder of the
products, and the station does the rest ([goes-hrit-reception.md](goes-hrit-reception.md#2-set-up-the-reception)).
In the Advanced mode the **SDR** and **Pipelines** sections are listed too, where every option of the
receivers and of the receptions is edited. Both change the same settings, so you can switch the mode at any
time without losing anything.

## Changing a setting

1. Open the section and change the fields. Under each field you see what it does, the accepted range and
   the unit. **Default** puts the original value back.
2. Press **Save**. If a value is not valid, the message appears next to the field and **nothing** is saved.
3. A field marked **Affects the reception** can interrupt a reception in progress: you are asked to
   confirm before it is saved.
4. Lists and tables are edited entry by entry: **Add an entry** adds a row, the bin button removes it.
   Names the station knows (a parameter, a pipeline, a satellite profile, a transmission) are chosen from
   a list; while that list loads, or if it cannot be read, the page says so instead of showing an empty
   list. A problem in one entry is shown on that entry.
5. A field marked **Needs a restart** is saved at once but only takes effect after the application
   restarts. After saving, the page lists the options that wait for a restart. If your installation
   allows it, the **Restart the application** button restarts it (after a confirmation); otherwise
   restart it from the service manager of your computer.

## Structured options

- **Network → Allowed client networks / Allowed host names:** one network (`192.168.1.0/24`) or host
  name per entry.
- **Processing → Performance profile overrides:** choose a parameter and enter its value; below the
  entry you see its unit, the accepted range and the value of the profile. On/off parameters have an
  **On**/**Off** list.
- **Satellites → Active satellite per pipeline:** choose the pipeline and the satellite profile. The
  Satellite Manager does the same with one button.
- **Satellites → Satellite frequency overrides:** choose the satellite profile, then the transmission;
  its verified frequency is filled in. Type the corrected frequency in MHz or kHz (with `.` or `,`).
  **Use the verified frequency** puts the verified value back; remove the entry to stop overriding.

- **SDR:** only the options that are not about one receiver (how often the station searches for receivers, the
  simulated receivers and the most receivers connected at once), with a link to the **SDR Manager**. The receivers, the
  remote sources and the raw IQ files are edited there, each in its own *Settings*
  ([SDR configuration](sdr-configuration.md), [IQ recording](iq-recording.md#playing-a-recording-back)).

Pipeline instances are still edited as JSON text in this version; their own screen replaces it.

## The interface language

*Interface → Interface language* is kept on the station, so every browser shows the same language, and
changes as soon as you save. A browser where you chose a language yourself keeps your choice.

## The look of the interface: station default and your own choice

An administrator sets the station defaults in *Interface*: dashboard style, dashboard layout preset, theme (light, dark or the colour scheme of the device), density and menu. They apply to
everyone who made no choice of their own, and to the sign-in screen, as soon as they are saved.

Each person chooses their own in *General → My interface*. Every choice has *Use the station default*. After you sign in the choices follow you to your other devices; a change takes
a couple of seconds to reach the station, and the line under the choices says whether it is saved there, kept in this browser only (nobody is signed in, or the station could not be reached)
or waiting. If you changed the same choice on two devices, the interface joins the changes choice by choice and, if they still collide, asks which to keep. The *Layout of list screens*
below and the Advanced mode are not part of this: they stay in each browser.

## When two people edit

If someone else saved a change after you opened the page, your save is refused with a message and
nothing is overwritten. Press **Load the current configuration** and make your change again.

## Passwords and secrets

Secrets are never shown by the application and never written to the settings file. The password of a
database server will be typed in its own field of the Database section (with the server engines, task 237): the
station keeps it in a separate file that only its own user can read, and the page will only tell whether it is
set.

Details of every option: [configuration reference](../operations/configuration.md).
