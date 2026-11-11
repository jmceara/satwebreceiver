# Dashboard

The Dashboard is the first page of the interface. It shows what the station knows about itself, with
real values only. What is not available yet is said to be unavailable; nothing is estimated or made up.

## General information

Five values, kept up to date while the page is open:

| Value | Meaning |
|---|---|
| System state | The state of the application, with one of these names: `Available`, `Running`, `Stopped`, `Initializing`, `Warning`, `Error`, `Not Implemented`, `Unsupported`. The names are the same in every language. For `Warning` and `Error` the reason is written next to the name. |
| Uptime | How long the application has been running, as `hours:minutes:seconds`, with days in front after one day (`2 d 03:04:05`). It advances every second between updates. |
| Operating system | Name and version of the system of the computer. |
| Hardware model | The model of the computer when it reports one, for example a Raspberry Pi. |
| Software version | The version of SatWebReceiver. |

A value the computer could not tell is shown as **—**. It never means zero; it means *not available*.

## When the connection is lost

The top bar shows the connection. While the browser cannot reach the application, the values that change
(state and uptime) are marked **outdated** and the uptime stops. They are updated again, and the mark
disappears, when the connection returns. The software version and the other fixed values are not marked.

If the first request fails, the General information card shows a message, the request identifier
(`Request ID: …`) and a **Try again** button. Give the identifier to whoever helps you: it finds the
matching line in the log.

## Information that is not available yet

Three more blocks are on the page. Each shows its name, the state `Not Implemented` and one sentence,
and nothing else:

| Block | Will show | Available from |
|---|---|---|
| System resources | CPU, memory, temperature and storage | A later version |
| SDR | The connected receiver and its settings | A later version |
| Processing | The satellite, the pipeline and the results of the reception | A later version |

## Related

- [Getting started](getting-started.md)
