# Windows USB drivers of the receivers

The Airspy and RTL-SDR drivers reach the receiver through libusb, which needs the **WinUSB** driver
bound to the unit. SatWebReceiver never installs or changes a driver.

## Check

Start the station and open the Devices page. A receiver that appears with its model is ready. A unit
listed as `Unidentified` or missing is held by another program or has another driver
([rtl-sdr.md](../hardware/rtl-sdr.md)).

In Windows, Device Manager shows the unit under *Universal Serial Bus devices* when WinUSB is bound.

## Install WinUSB with Zadig

[Zadig](https://zadig.akeo.ie) is the tool the RTL-SDR Blog and many SDR projects point to. Download it
from that address only.

1. Plug the receiver in and close every program that uses it.
2. Run Zadig. In *Options*, turn on *List All Devices*.
3. Select the receiver: an RTL-SDR shows as `Bulk-In, Interface (Interface 0)` or with `RTL2838` in its
   name (USB ID `0BDA 2838` or `0BDA 2832`); an Airspy shows its name (USB ID `1D50 60A1`). **Check the
   USB ID before going on**: replacing the driver of a keyboard, mouse or storage device makes it stop
   working.
4. Choose `WinUSB` as the target driver and press *Replace Driver*. For an RTL-SDR with two interfaces
   only interface 0 needs it.
5. Unplug the unit, plug it in again and open the Devices page.

To undo, uninstall the device in Device Manager with *Attempt to remove the driver for this device*
checked and plug it in again.

## Status

| Receiver | Verified |
|---|---|
| Airspy Mini | WinUSB bound and receiving on Windows 11 ([airspy.md](../hardware/airspy.md#real-hardware-tests)); whether Windows binds it without Zadig was not checked |
| RTL-SDR Blog V3 | Receiving on Windows 11 with the RTL-SDR Blog library ([rtl-sdr.md](../hardware/rtl-sdr.md)); the driver installation itself was not repeated in a task |

The steps above were written from the tools' documentation and were not executed as part of task 137.
