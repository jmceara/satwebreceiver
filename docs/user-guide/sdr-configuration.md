# SDR configuration

How the station treats the SDR receiver. This version covers the **Bias-T**; the connection, frequency and gain
parts follow with the SDR screen (task 160), and until then the interface has no SDR controls.

## Bias-T safety

Some receivers can send a small DC voltage up the antenna cable to power an amplifier (LNA) or an active
antenna. That is the **Bias-T**. Switch it on only when an LNA or an active antenna that expects that voltage is
connected. On an input that does not expect it (a plain antenna with a DC path to ground, a short circuit, a
passive filter or another receiver) it can **damage equipment**.

What the station does:

- The Bias-T is **off** every time a receiver connects, and for every receiver you have never switched it on for.
  Nothing in the station switches it on by itself.
- It is switched on only when **you** switch it on. The station then remembers your choice for that receiver
  (`biasTee` in the [configuration reference](../operations/configuration.md#sdr-device-entries)) and applies it
  again when the receiver connects or reconnects, for example after the USB cable is moved or the application
  restarts. Switch it off to stop that. If you remove the LNA, switch the Bias-T off first.
- A receiver that has no controllable Bias-T refuses the command, and the station says so. Not every receiver has
  one, and a receiver is not assumed to have one.
- The state shown is the one the station can vouch for: **read back** when the receiver reports it, or
  **commanded** when it can only be told what the last command was (it is then what was asked, not something
  measured). While the receiver is disconnected or being reconnected the state is **unknown**.
- When the receiver is disconnected from the station, and when the application stops, the Bias-T is switched off.
  If the receiver is unplugged or the application is killed while the Bias-T is on, the receiver may stay
  powered until it is connected again or unplugged from the computer. Remove the LNA's power source in that case
  if it matters.
- Every change is written to the log (category SDR) with who asked for it: you, the stored configuration, a
  reconnection or a shutdown.

Limits of each receiver (voltage, maximum current, which port) come from the receiver's own documentation and
are shown with its capabilities when its driver declares them; check them against your amplifier before you
switch the Bias-T on.
