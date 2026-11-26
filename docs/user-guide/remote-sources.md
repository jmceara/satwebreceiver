# Remote SDR sources

A remote source is a receiver plugged into **another computer** (for example a Raspberry Pi in the garden) that
shares it over the network. The station connects to it like to any receiver: it appears in the SDR Manager, in the
Dashboard and in the list of sources of a reception. Two protocols are supported:

| Protocol | What the server is | Default port | Notes |
|---|---|---|---|
| **rtl_tcp** | `rtl_tcp`, from the RTL-SDR packages | 1234 | One client at a time. Sends the whole band as 8-bit samples |
| **SpyServer** | Airspy SpyServer | 5555 | Several clients, one of which controls the receiver. Can send a smaller band |

Remote sources are added and edited in the **SDR Manager**, an *Advanced mode* screen (the switch at the end of the Configuration page).

## Security first

These protocols have **no password and no encryption**. Anybody who can reach the server's port can use the receiver.
Keep the server on your local network, or reach it through a VPN or an SSH tunnel, and use a firewall rule on the server
to say who may connect. The station only connects to the addresses you write here, and nothing about the station is sent.

## Adding a source

1. Open the **SDR Manager** (menu *Reception*). **Configuration → SDR** has a link to it.
2. Press **Add a remote receiver**, then fill in:
   - **Name**: how the source is called in the interface.
   - **Identifier**: letters, digits and hyphens. It names the receiver (`rtltcp:net:<identifier>`) and cannot be changed
     once the source is saved.
   - **Protocol**, **Host** (a name or an IP address, without `http://` or a port) and **Port**.
   - The time limits and the reconnection policy (below). The defaults suit most networks.
3. Press **Save** in the window. The source is listed at once, without restarting the station.
4. Choose the saved source in the list and press **Test connection**. The station opens it once and tells you what the server greets with
   (for an rtl_tcp server the tuner and the number of gain steps), or why it could not be reached: the name is unknown,
   nothing listens on that port, the server did not answer in time, it is busy with another client, or it does not speak
   this protocol. The test needs the changes to be saved first, and it needs a free place among the connected devices.

### The estimated bandwidth

The source's **Settings** show an **estimate** of the data the server sends, for a sample rate you choose. rtl_tcp sends two bytes per
sample, so 2.4 million samples a second are about 38 Mbit/s. A SpyServer sends the band after its *decimation* and in
the format you chose (8 bits are half of 16 bits). A Raspberry Pi 3, or a Wi-Fi link, may not carry a high rate
reliably. This is an estimate, not a measurement: once the source is connected, the SDR Manager and the Dashboard show
the **data received** that the station really measures.

### Changing or removing a source

A source that is **connected** keeps its host, port, protocol and options: disconnect it in the SDR Manager before you
change them or remove the source (the station refuses the save and says so). Its name and its reconnection policy can
change at any time.

## Using a source

In the **SDR Manager** the source is an item of the list marked *Remote · rtl_tcp* (or *SpyServer*), with its address. **Connect** it
like any receiver, then configure and tune it. In a reception (**Configuration**, **Pipelines**), choose it in the list
of sources: it is listed with its address and its state.

The line under the name says what the source is doing:

| You see | Meaning |
|---|---|
| *Connected* | The server answers and the station receives from it |
| *Connecting to the server* | The station is opening the connection |
| *Reconnecting: attempt 3, next try in 8 s* | The server cannot be reached. The station keeps trying by itself, waiting longer after each failure (up to the longest wait you set), and no button needs to be pressed. The last failure is written below in plain words. A reception that uses the source goes on by itself when the server comes back |
| *Waiting: the last attempt did not reach the server* | The source was not connected, and the last test or attempt failed |
| *Not connected: it will not retry by itself* | The failure cannot be cured by trying again, for example another protocol is listening on that port. Check the protocol and the port, then press **Connect** |
| A standard state (*Not Implemented*, *Unsupported*) | This version of the station cannot open that protocol |

**Disconnect** also stops a reconnection that is under way.

If the server is **turned off** when the station starts, the source simply appears as *Reconnecting* and connects when
the server answers.

### A SpyServer that another client controls

A SpyServer lets one client control the receiver. When another client does, the card shows **Read only** and says
*Another client controls this receiver*. The settings shown are the server's: the station follows them and its controls
are disabled. When the controller lets go, the station takes control back.

### The receiver behind the address changed

If the address now serves a **different receiver** (for example you plugged another dongle into the server), the card
shows a warning that names it. When the stored settings fit the new receiver, they are applied; otherwise a reconnection
is refused until the right receiver comes back, and an operator's own **Connect** accepts the new one with its default
settings. Disconnect and connect again to clear the warning.
