SatWebReceiver for Windows (64-bit)

Windows 10 or 11, 64-bit. Nothing has to be installed: the libraries of the Airspy and RTL-SDR
drivers are the .dll files next to the program and must stay there.

Run
  satwebreceiver.exe
  Then open http://127.0.0.1:8790 on the same computer. Data is written to .\data
  (another place: --data-dir <path>). Stop it with Ctrl+C.

USB driver of the receiver (once per receiver)
  Windows needs the WinUSB driver bound to the SDR. If the receiver does not appear in the program,
  install WinUSB with Zadig (https://zadig.akeo.ie) and choose only the receiver in the list:
  replacing the driver of another device makes that device stop working. The program never installs
  drivers. Steps: docs/operations/windows-usb-drivers.md in the source repository.

Version and source revision: BUILD-INFO, or satwebreceiver.exe --version
Licences: licenses\ (SatWebReceiver is GPL-3.0-or-later). The sources of the bundled libraries are
distributed beside this archive (the file ending in -library-sources.zip).
