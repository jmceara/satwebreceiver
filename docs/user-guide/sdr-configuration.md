# SDR configuration

How to find your SDR receivers and set them up, and how the station treats the **Bias-T**. You never type a
device identifier or any JSON: the station shows the receivers it detects, and the forms are built from what each
receiver reports it can do. Live control while receiving (frequency and gain of a running receiver) follows with the
SDR screen (task 160).

A receiver plugged into **another computer** (rtl_tcp or SpyServer) is a *remote source*: see [remote-sources.md](remote-sources.md).

## Detecting and configuring a receiver

You do not need this page to receive a satellite: the simple setup (**Configuration → Reception**, see
[GOES HRIT reception](goes-hrit-reception.md#2-set-up-the-reception)) chooses a receiver, adds it with settings the
decoder accepts, and keeps the **Bias-T off** unless you switch on its one switch there, behind the same warning as
below. To set every option of a receiver yourself, turn on **Advanced mode** in **Configuration → General**: the
**SDR Manager** and the **SDR** section of Configuration appear.

Open the **SDR Manager** (menu *Reception*, advanced mode). It lists every receiver the station knows: the ones
plugged into this computer, the remote sources, the receivers you configured that are not plugged in now and the raw
IQ files you declared. Each shows its state, its connection, its address (a serial number only by its last characters)
and, when a pipeline is using it, which one. **Configuration → SDR** keeps only the options that are not about one
receiver and a link to this screen.

- **Refresh** searches again right now. Use it after you plug a receiver in; the list also follows the receivers
  by itself every few seconds. While the search runs the button is disabled. If a search ran a moment ago, or is
  still running, the station says so and does not search again. A receiver that is receiving is never disturbed by a
  search; the station may postpone the search of that driver and says so.
- **No receiver listed?** Check the USB cable and port (a port on the computer, not a hub), that the driver of the
  receiver is installed and built into the station, and the permissions: on Linux the user that runs the station
  needs a udev rule for the receiver; on Windows the receiver uses the WinUSB driver (installed with Zadig) and no
  other program may hold it.
- Choose a receiver and open its **Settings**: they are kept for that receiver, even when it has none yet. The receiver
  is named after its identifier; you type nothing for it.

### The settings of a receiver

The settings are generated from the capabilities the receiver reports, in groups: **Connection** (a remote source's
address, starting and reconnecting), **Reception** and **Calibration** (the settings particular to the model). If the
station has not read the capabilities yet and the receiver is free, **Read from the device** opens it for a moment
(nothing is changed on it). If it cannot (the receiver is in use, or was not detected) the screen says so, and the
startup and reconnection options below still work.

- **Startup:** connect when the station starts, and record IQ when the station starts.
- **Reconnection:** reconnect automatically after an unexpected disconnection, the wait before the first attempt and
  the longest wait between attempts.
- **Receiver settings:** turn on *Apply these settings when the device connects* to keep the values below and apply
  them every time the receiver connects. They start from the GOES HRIT frequency and rate (or the nearest values the
  receiver accepts). The center frequency, the sample rate, the bandwidth, the sample format, the gain (a preset, one
  value for all stages, or each stage with a slider and a number showing its unit, range and step), the automatic gain
  control and any setting particular to the model are all offered **only as the receiver supports them**. What the
  receiver does not have is shown as **Unsupported**, never hidden and never simulated. A value the receiver does
  not accept is marked and cannot be saved until it is fixed.
- **Bias-T:** a switch with a warning before it powers the antenna input (see [Bias-T safety](#bias-t-safety)), or
  *Unsupported* when the receiver has none the station can control.

Press **Save** at the bottom of the settings: nothing is stored until you save, **Discard** drops your edits, and the
station checks the change and tells you which control has a problem. Leaving the receiver with unsaved edits asks first.

### Receivers that are not plugged in

A configured receiver that is not detected is listed as **Not detected**. You can still edit its settings: they apply
when it is detected. The screen uses what the receiver supported when the station last read it (since the application
started), or shows only the startup and reconnection options when it never read it. **Remove** deletes its settings
after a confirmation; the receiver itself is not touched.

### Raw IQ files

A raw recording from another tool is a receiver too once it is declared (see [IQ recording](iq-recording.md#playing-a-recording-back)):
press **Add a raw IQ file**, or choose the file in the list to see its path, format, sample rate, center frequency and the
reception that uses it, and to change them in its **Settings**. **Remove** stops declaring the file; the file itself is
not deleted, and a pipeline that uses it can no longer start.

## SDR Manager

The **SDR Manager** (menu *Reception*) lists the receivers the station detected. For each one you can:

- **Details** — shows the status (state, manufacturer, masked serial, firmware, the pipeline that uses it, temperature
  and lost samples when the receiver reports them) and what the receiver supports (frequency, sample rates,
  bandwidth, gain stages, AGC, Bias-T), as its driver reported it. Nothing is guessed from the model: a receiver whose
  capabilities were never read says so and offers no control until you read them from the device.
- **Connect** and **Disconnect** — open and release the receiver. A receiver a pipeline is using cannot be
  disconnected or changed here: the screen names the pipeline, and stopping it lifts the refusal.
- **Settings** — frequency, sample rate, bandwidth, gain and AGC of an open receiver. Each control shows the unit and the
  range the receiver accepts. A feature the receiver does not have is shown as **Unsupported**. A setting the receiver
  cannot change while it is receiving is disabled and says so. The station answers each refusal with its reason.
  A receiver that was never configured needs its first configuration (frequency, sample rate and gain together);
  the values offered are a starting point, and nothing is sent until you press **Apply**.
- **Bias-T** — see below. Switching it on asks for a confirmation; switching it off does not.

Values that are not known appear as an em dash, never as zero. Simulated receivers are labelled *Simulated*.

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
