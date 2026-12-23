# Text Search

**Text Search** (menu *Reception*, in the Advanced mode) searches the text your station received from the satellites: the
**EMWIN bulletins** (weather text products) and the **GOES DCS messages** (data collection platforms). Everything on the page was
received by your station; nothing is a sample. You need the permission to view receptions; exporting also needs the permission to export files.

If the station runs without the text database, the page says *Not Implemented* and explains that there is nothing to search. A source that has not
received anything yet says so instead of showing an empty table.

## Choosing the source

The **Source** list at the top picks what to search. Under it the page says how many records the source holds and the time range they cover (UTC).
Each source has its own fields, so changing the source clears the filter, the sort and the page (the page size is kept).

**A record is searchable as soon as it is received.** The station writes new records to the disk in batches, so one can take up to one flush interval to reach
the disk; until then it exists only in memory, and the search reads both. A power cut or a crash loses at most one flush interval of records (60 seconds by default), never the older ones.

## Building a filter

The filter is made of **groups** and **conditions**.

- A **condition** is *a field*, *an operator* and *a value*: for example *Station* *contains* *KWBC*. The operators offered depend on the type of the field
  (text, number, date and time, a choice from a list, yes or no); a number is never compared as text, and a field with a fixed list of values lets you
  tick the values.
- A **group** joins its conditions: *all of the conditions are true* (AND) or *any condition is true* (OR). A group can hold other groups, so
  *A and (B or (C and not D))* is one filter. *Negate this group* inverts its result (NOT).
- *Add a condition* and *Add a group* grow the group they are in; the bin buttons remove a condition or a group. Taking away the last condition of a group
  takes the group away too (the top group stays and becomes empty). The station accepts up to 5 levels of groups and 50 conditions; the buttons are
  disabled, with the reason, at the limit.

Below the builder, **The filter says** writes the whole filter in words, so you can check it before running it. *Clear all* removes every condition.

**Values.**

- *is one of* and *is none of* take a list: tick the values of a choice field, or write one value on each line.
- *is between* takes two values; bounds in the wrong order are put in order.
- *is empty* and *is not empty* take no value.
- A **date and time** is written in **UTC**, as the table shows it.
- **Text of the message.** The *Text* field has the operator *has the words*, a full-text search: separate the words with spaces (all must be present),
  end a word with `*` to match its beginning (`thunder*`), and put a phrase in double quotes (`"flash flood"`). *contains*, *starts with* and *ends with*
  also work on the text, but they read every record, so they are slower on a large database.

Press **Search** to run the filter. A condition with a missing or impossible value is marked next to it and nothing is sent. If the station refuses the filter
(a value too long, too many conditions), your filter is kept and the failing condition is marked with the reason, so you can correct it.

## The results

The table shows the matching records, newest first unless you sort.

- **Columns.** *Columns* opens the chooser: tick the fields to show and use the arrows to put them in order; *Back to the default columns* undoes it. The choice is
  remembered in this browser for each source (and travels in the address).
- **Sort.** Select a column heading to sort by it (ascending, descending, then none). Hold **Shift** while selecting another heading to add it as a second or
  third key; the numbers next to the arrows give the order of the keys. Columns the station cannot sort by (the text and the heading words) have no button.
- **Pages.** Choose 25, 50, 100, 250 or 500 rows a page; use *first*, *previous*, *next* and *last*, or type a page number. When the station could not count
  the matches in time, the page says so, *last* is disabled and *next* follows what the station found. The deepest page the station serves is the one that starts at the
  50 000th record; for more, narrow the filter or export.
- **Long text.** A long cell is cut; *Show more* expands it, and for a very long text *Open the whole record* shows all of it.
- **Refresh.** *Refresh* asks again. *Refresh every 30 seconds* is off until you turn it on; the page never polls by itself.
- **Busy station.** If too many searches are running, or yours took too long (the station gives each search 5 seconds), the page says so and offers *Try again*;
  narrow the filter for a slow one.

The whole view (source, filter, columns, sort, page size and page) is in the address of the page, so you can reload it or send the address to someone with an
account on the station and the same search opens.

## A record

The button at the start of a row opens the record: every field and the **whole text** in a monospace block, with *Copy the text*. *Previous* and *Next* move through
the records of the page. For a bulletin the detail names the stored file; the file itself is not offered for download here, and the name says *None* when the file was never
stored or the retention policy removed it (the record stays searchable).

## Saved filters

Above the builder, **Saved filters** keeps a search for you (each user has their own, up to 50). Choose one to load its filter, columns, sort and page size.
*Save as…* stores what is on the screen under a name (1 to 80 characters, unique among yours), *Save* overwrites the chosen one, *Rename* changes its name and
*Delete* removes it after a confirmation.

## Export

*Download CSV* and *Download JSON* export **every record the filter matches**, not only the page, with the columns and sort on screen. The buttons are disabled,
with the reason written beside them, when nothing matches or when the result has more than 100 000 rows (narrow the filter). A very long export is built while the station
streams it: the page says *Preparing the file…* and then names the file and its rows. The text is guarded against spreadsheet formulas, and the files and their columns
are described in [Exporting your data](export.md). Each export is recorded in the Security log with who, what source, format and how many rows (never the text).

## Where the idea comes from

The filter builder (groups of conditions where each group has its own AND/OR and each condition is a field, an operator and a value chosen by the user) comes from the
dynamic filter of the station owner's *flightdata_feeder* project. Here the groups form a tree of up to five levels with NOT, the operators depend on the type of the field,
and the station checks every field, operator and value before it touches the database.
