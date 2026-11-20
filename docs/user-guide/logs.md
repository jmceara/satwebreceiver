# Logs

The Logs page shows what the application wrote to its log: what it did, what went wrong and when. You read it from the browser, so you do not
need access to the station. It is in the **System** group of the menu (Advanced mode; the address `/logs` always works) and needs the permission
`logs.view` (operators and administrators). All times are UTC.

## Live

The **Live** tab shows the entries as the application writes them, the newest first. It starts empty: what was written before you opened the page
is in the **History** tab.

- **Pause** stops adding entries to the screen so you can read; the page says how many arrived meanwhile and that they are in the History.
  **Resume** continues. **Clear the screen** empties the list.
- The screen keeps the latest 500 entries.
- If the log is faster than the connection can carry, the page says how many entries or messages were lost between the station and the screen.
  Nothing is lost from the log itself: the files hold everything.
- If the connection to the station drops, the page says so and reconnects by itself.

## History

The **History** tab reads the log files of the station: 50 entries per page, the newest first. It says how many entries match. The log is kept in a
few files of a limited size (5 files of 5 MiB by default), so it holds the latest days or weeks, not everything. If reading the files takes too long the
page says the search stopped early and older entries may be missing; narrow the range of times.

## Filters and search

Both tabs share the filters:

- **Categories**: System, SDR, Acquisition, Processing, Decoder, Satellite, Pipeline, Storage, Image, Network, Security and Frontend. Select none to see
  all. The **Security** category is shown only to administrators.
- **Level and worse**: *Warning* shows warnings and errors; *Error* shows only errors; *Debug* and *Trace* show everything the station records at that detail
  (the station records *Information* and worse unless its log level was changed in the configuration).
- **Search**: words that must **all** appear in the message or in a field (for example `airspy opened`). Case does not matter. At most 128 characters.
- **From** and **To** (History only): a range of UTC times.

Select an entry to open its **fields** (the device, the path, the reason: whatever the application recorded with it).

## Saving

At the bottom of the History tab:

- **Export as text** and **Export as JSON lines** download the entries that match the filters and the range, oldest first, up to 8 MiB. JSON lines is for
  tools; text is for reading.
- **Diagnostic bundle** downloads one `.tar` file for a support request: the latest 2 000 entries, the version, the platform and its performance profile, and
  the configuration with every secret removed (the location of your station is replaced by whether one is registered). Open it before you share it: file
  paths and device names of your installation are in the log entries.

The log never holds passwords, tokens or keys, and an export or a bundle goes through the same removal again. An administrator's export includes the Security
category; an operator's does not.

## Errors of the interface

When the page you are using fails unexpectedly, the interface reports it to the station, which writes it to the **Frontend** category (at most a few reports a
minute). Look there when a screen shows "This screen stopped working".
