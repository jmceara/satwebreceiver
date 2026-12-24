# Animation export

The Image Animation module exports the animation it shows as an **animated GIF** or an **MP4** video. This page is for the person who
administers the station: what is needed, how to install the MP4 program on each platform, the limits, and what to check when MP4 says
*Unsupported*. How to use the export is in [../user-guide/image-animation.md](../user-guide/image-animation.md#export).

## What is always there and what is not

| Format | Needs | Notes |
|---|---|---|
| GIF | Nothing | Always available. A single-channel image keeps its 256 gray levels exactly; a colour animation uses one palette of up to 256 colours for the whole file |
| MP4 | An `ffmpeg` program you install and name | Not part of the software and not distributed with it. Without it MP4 is shown as **Unsupported** with the reason; nothing is simulated |

The export reads the **previews** of the images (not the originals), so it does not load the station like a full processing of the
images, runs **one job at a time** at low priority behind the reception, and keeps at most four more waiting. The result is stored in the
`derived/` area as a product of type `animation`, with the parameters it was made with, and listed in the Image Gallery; the originals are never
changed.

## Installing `ffmpeg` for MP4

The station only needs an executable that accepts the usual `ffmpeg` command line and has the H.264 encoder (`libx264`). It is run as a separate
program, with a fixed command (no shell is involved and no text you type reaches it).

| Platform | How |
|---|---|
| Raspberry Pi OS, Debian, Ubuntu (Linux ARM64 and x86_64) | `sudo apt install ffmpeg`; the program is `/usr/bin/ffmpeg`. Debian builds include `libx264` |
| Other Linux | The package of your distribution, or a static build from the project's download page; use the absolute path of the file |
| Windows x86_64 | Download a build from the FFmpeg project's page of Windows builds (a build with `libx264`), unpack it to a folder you control, for example `C:\Tools\ffmpeg`, and use `C:\Tools\ffmpeg\bin\ffmpeg.exe` |

Then set **Configuration → Images → ffmpeg program** (Advanced mode) or `images.animationFfmpegPath` in `satwebreceiver.json` to the
**absolute path**. A relative path is refused: what runs must not depend on the search path. The path is probed when it changes and at start:
the station runs `<program> -version` (5 seconds at most) and keeps the first line it prints; that line is shown in the export dialog.
Choose a folder only the administrator can write: whoever can replace that file can make the station run another program.

## Limits

| Limit | Value | Where |
|---|---|---|
| Frames of an animation | the newest `images.animationMaxFrames` (96 by default, 10 to 300) | Configuration |
| Frame size | longest side from 256 pixels to `images.previewMaxSide` (the previews are the source), 768 by default | The export dialog |
| Speed | 1 to 20 frames per second | The export dialog |
| Hold of the last frame | 0 to 2 000 milliseconds | The export dialog |
| File size | `images.animationMaxExportMib` (200 MiB by default); a larger export is stopped and nothing is stored | Configuration |
| MP4 time | 10 minutes; the program is stopped after that, and when the job is cancelled | Fixed |
| Waiting jobs | one running and four waiting; a sixth request is refused until one has ended | Fixed |
| Watermark (task 395) | with `images.watermark.scope` other than `off` each job makes a second file, the marked copy, from the same frames: it takes about as long again, counts against the file size limit on its own, and its failure leaves the original stored. The MP4 copy is made by the same `ffmpeg` | Configuration |
| Comparison animations and contact sheets (task 250) | the longest side of a composed picture is capped by the memory of the station: 1 024 pixels up to 1 GiB (a Raspberry Pi 3, or when the memory is unknown), 1 536 up to 4 GiB, 2 048 above; at most 900 frames in a transition; 9 panels | Fixed by the profile |

## When MP4 says *Unsupported*

The reason is on the screen and in `GET /api/v1/animations/capabilities`:

| Reason | What to do |
|---|---|
| No ffmpeg program is configured | Install it and set the path |
| The path must be an absolute path / is not a file / does not exist | Correct the path |
| The program could not be started | The file is not an executable for this platform, or the account running the station may not run it (on Linux: `chmod +x`) |
| The program did not answer `-version` / exited with an error / printed no version line | The file is not `ffmpeg`, or it is damaged: run it by hand with `-version` |

An export that starts and then fails ends as *failed* with the last lines the program printed (for example a missing H.264 encoder): use a build
that includes `libx264`. The station logs the state of the program at start in the `Images` log.

## Checking MP4 with a real program

The automated tests never need `ffmpeg` (they use a stand-in program that records its command line). To check a real one: configure the path,
open an animation of at least two frames, export an MP4, wait for *done*, download it and play it in a browser; the file is H.264 in
`yuv420p` with the index first (`+faststart`), the dimensions padded to even numbers.
