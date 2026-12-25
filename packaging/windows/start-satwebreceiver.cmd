@echo off
rem SPDX-License-Identifier: GPL-3.0-or-later
rem The program directory is read-only for a normal user, so the data goes to the profile of whoever starts the station.
title SatWebReceiver
"%~dp0satwebreceiver.exe" --data-dir "%LOCALAPPDATA%\SatWebReceiver" %*
if errorlevel 1 pause
