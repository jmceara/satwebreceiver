SatWebReceiver for Linux (64-bit)

Needs glibc 2.31 or newer: Debian 11, Raspberry Pi OS (Bullseye, 64-bit), Ubuntu 22.04, or later.
Nothing has to be compiled or installed: the USB libraries of the Airspy and RTL-SDR drivers are
in lib/ and must stay next to the program.

Run
  ./satwebreceiver
  Then open http://127.0.0.1:8790 on the same computer. Data is written to ./data
  (another place: --data-dir <path>).

Allow your user to open the SDR receiver (once, then unplug it and plug it in again)
  sudo cp udev/*.rules /etc/udev/rules.d/
  sudo udevadm control --reload-rules
  sudo usermod -aG plugdev "$USER"      # then sign out and in again

Version and source revision: BUILD-INFO, or ./satwebreceiver --version
Licences: licenses/ (SatWebReceiver is GPL-3.0-or-later). The sources of the bundled libraries are
distributed beside this archive (the file ending in -library-sources.tar.gz).
