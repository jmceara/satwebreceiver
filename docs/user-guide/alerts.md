# Alerts

*Draft: the alerts chapter is completed by task 322.*

The **Alerts** page lists the alerts the station raised and, below the list, the rules that raise them. Alerts only
inform: nothing on this page acts on the station.

## Rules

Each rule watches one source (a receiver lost, a pipeline in error, products not received, and so on) and raises an alert
when its condition holds.

- **Source.** Every source of this version can be chosen. A source a later version adds and this one does not read is listed
  as *Not Implemented*: a rule kept on it is stored but never fires.
- **Condition.** The conditions the source accepts: a state is in effect, an event happens, a value is above or below a
  threshold, or nothing arrived for the time of the threshold.
- **Threshold.** In the unit shown on the field (for example celsius, percent or minutes); the accepted range is shown below it.
- **Duration.** Seconds the condition must hold before the alert is raised; 0 raises it at once.
- **Severity** and **Enabled.** An enabled rule is evaluated; the switch in the list enables or disables it at once.

Choose **Add rule** to create one, **Edit** to change one and **Delete** to remove one (the alert history is kept). A rule
takes effect without restarting the station. If a value is refused, the station's message appears at the top of the form and
nothing is saved. If someone else changed the configuration in the meantime, the rules are read again and the change must
be repeated.

Changing rules needs the permission to change the configuration; without it the rules and noise settings are shown but cannot
be edited.

## Noise settings

- **Repeat interval.** Minutes between repeats of an alert that stays active; 0 never repeats.
- **Grouping window.** Seconds in which the alerts of one rule are joined in one; 0 joins none.
- **Quiet periods.** Daily windows, in the station time zone, in which alerts are held back, on the chosen days; an end earlier
  than the start ends on the next day. Alerts at or above the *least severity during quiet periods* still pass.
