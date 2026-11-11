# Configuration

The **Configuration** page changes the settings of the station from the browser. Every change is
checked by the application before it is saved, and saved safely: if something goes wrong the previous
configuration stays.

## Sections

One entry per section on the left: General, Network, Interface, Security, SDR, Satellites, Antenna,
Pipelines, Processing, Storage, Images, Monitoring and Plugins. A section whose options do not exist yet
says `Not Implemented`.

## Changing a setting

1. Open the section and change the fields. Under each field you see what it does, the accepted range and
   the unit. **Default** puts the original value back.
2. Press **Save**. If a value is not valid, the message appears next to the field and **nothing** is saved.
3. A field marked **Affects the reception** can interrupt a reception in progress: you are asked to
   confirm before it is saved.
4. A field marked **Needs a restart** is saved at once but only takes effect after the application
   restarts. After saving, the page lists the options that wait for a restart. If your installation
   allows it, the **Restart the application** button restarts it (after a confirmation); otherwise
   restart it from the service manager of your computer.

## The interface language

*Interface → Interface language* is kept on the station, so every browser shows the same language, and
changes as soon as you save. A browser where you chose a language yourself keeps your choice.

## When two people edit

If someone else saved a change after you opened the page, your save is refused with a message and
nothing is overwritten. Press **Load the current configuration** and make your change again.

## Passwords and secrets

Secrets are never shown by the application. No option holds a secret in this version; when one does
(authentication), the page will only tell whether it is set.

Details of every option: [configuration reference](../operations/configuration.md).
