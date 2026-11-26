# Layout of list screens

Some screens are lists of things: the **receivers**, the **satellites**, the **plugins**, the **pipeline
instances** (the receptions), in Administration the **users**, and the satellites to point at on the *Satellite*
tab of **Antenna Alignment**, where the list is drawn under the tabs of that page. They all work the same way: you choose
an item, you see its state, its actions and its information, and you change its settings in the same
place. What changes between the layouts is only *where* things are placed on the screen. You can pick the
one you like best.

## Choosing a layout

Open **Configuration → General** and find **Layout of list screens**. It is in both interface modes. Each
choice has a small drawing and one sentence; pick one and it applies at once, with nothing to save. The line
under the choices says what this browser is using now, for example *List + detail (automatic)*.

| Choice | How it looks |
|---|---|
| **Automatic** (the default) | *Levels* on a narrow window (880 pixels or less, such as a phone) and *list + detail* on a wide one. It follows the window as you resize it. |
| **List + detail** | The list on the left and the chosen item on the right, on one surface. |
| **Table + side panel** | A wide table of the items, with a search, an *All / Needs attention* filter and, where it makes sense, a quick action on each row (for example *Start* on a reception). Opening an item slides a panel over the right side. |
| **A page per item** | A plain list first; each item opens as a page of its own, with a *Back* link, tabs and, for settings, a list of groups beside the fields. |
| **Levels** | One level at a time, in one column: the list, then the item, then its sections, then a group of settings. Made for a thumb. |

The choice is kept **by this browser only**. A phone can use *Levels* while your computer uses *Table + side
panel*; changing one never changes the other. Clearing the browser's data goes back to *Automatic*. The
choice never changes the station: no setting, reception or file is touched.

## What is the same in every layout

- **The address.** An item and its section are in the web address, for example
  `/sdr-manager/<receiver>/settings`. A link, a bookmark and the browser's *back* button work in every
  layout, and changing the layout keeps you on the same item and section.
- **The same items and information**: the same states (always a name and a shape, never only a colour), the
  same alerts with their links (such as *Open the receiver*), the same actions and the same sections.
- **Settings in groups.** In the **Simple** mode an advanced field is not shown, and a line tells you how
  many more settings the Advanced mode adds; in the **Advanced** mode every field is there with its option
  key. Press **Save** at the end of the section to store *this item's* settings; **Discard** drops your
  edits. Nothing else on the screen is sent.
- **Leaving with unsaved changes asks first.** If you change the item, the section, close the side panel or
  use the browser's *back* button while you have edits that are not saved, the screen asks *Leave without
  saving?* and you can stay.
- **Adding** (a new receiver, a new reception, a new user) still opens a dialog, and **removing** always asks
  to confirm.

## Using the table and the side panel

The name of an item and the arrow at the end of its row both open the panel. The panel has a close button
(**X**) and also closes with the **Esc** key or by clicking the dimmed area; the cursor goes back to the row
you opened. While it is open the rest of the page cannot be reached with the keyboard, so Tab stays inside
the panel. On a phone the panel takes the whole width, and the table keeps only the state, the name and the
arrow.

## Using *A page per item* and *Levels*

On the page of an item, **Back to** the list is the first link on the page. Settings are shown as a list of
groups with the number of fields in each one, and one group beside it; on a phone the list of groups becomes
a choice above the fields. In *Levels*, each step opens a new screen with its own back link, and the
browser's *back* button goes up one level too. The settings you have already changed in a group are kept
while you visit another group, and the **Save** bar appears as long as something waits to be saved.

## Screens in full screen on the phone

The alignment of the antenna with a phone has two full-screen views, *Point* (compass and tilt) and
*Signal* (the quality while you adjust). They are not part of this choice: see
[Antenna Alignment](antenna-alignment.md#field-mode-aiming-with-a-phone).

## If something is not as described

- The layout did not change: you are probably using another browser or a private window, which keep their own
  choice. Check the line under the choices.
- A screen not listed above (the gallery, the spectrum, the logs and others) looks the same in every layout;
  only the screens that are lists of records follow it.
- These layouts have been checked automatically in a computer browser at a computer and at a phone width; they
  have not been checked on a real phone yet.
