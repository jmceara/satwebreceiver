# The Simple mode

This is what you see when you open the station for the first time. It has three screens, **Images**, **Antenna** and **Settings**, and it
shows one kind of picture: the whole Earth in colour, sent by a GOES satellite about every 30 minutes. Everything else the station can do is in the
[Advanced mode](#the-advanced-mode).

You need an antenna for GOES, a receiver on a USB port of the station computer, and a place outdoors with a clear view of the sky towards the satellite.

## The first steps

The station asks one thing at a time. Each answer is saved when you press **Continue**, so you can stop and go on another day.

1. **Where are you?** Use the location of the device, type your city, or tap the map. A few kilometres of error change nothing. The location stays in
   your station. The browser gives the location of the device only at an address that starts with `https`, or on the station computer itself.
2. **Which satellite?** The best one for your place is already chosen. The others say why they cannot be chosen. If none of them reaches your place, the
   step ends there and offers the Advanced mode, where the satellites still being tested can be tried.
3. **Your receiver.** Plug it in and it appears by itself. **Power through the antenna cable (Bias-T)** sends electricity up the cable: leave it off
   unless the manual of your amplifier asks for it. In the wrong case it can damage the equipment.
4. **Point the antenna**, as explained below. **Do it later** leaves it for another time.
5. **The first picture.** The page shows what the station is doing. It can take more than half an hour. You can close the page: the station goes on.

If a screen says that **anyone on your network can change this station**, create the password
([administration](administration.md#create-the-first-administrator)).

## Point the antenna

1. On the computer, open **Antenna**, then **Align again** (in the first steps, the page is already there). Read the code with the camera of
   the phone. The phone must be on the same Wi-Fi.
2. Rest the phone on the arm of the antenna, with its top pointing the same way as the antenna, and press **Start**.
3. **Direction:** turn the antenna until the page says it is right. Fix it, then press the button to continue.
4. **Height:** tilt it without turning it. Fix it, then press the button.
5. **Signal:** move it very slowly, wait two seconds after each movement, and stop where the percentage is highest. Below 500 corrections it is good.

- **The compass only works at an address that starts with `https`.** At another address the phone says in words where to point and shows the signal,
  which is enough to finish. How to turn `https` on: [remote access](remote-access.md).
- With the certificate the station makes for itself, the phone shows a security warning first. The page on the computer says what to touch. Go on only if the
  address on the phone is the same one.
- If the page of the computer says that the phone cannot open its address, open the station by its address on your network instead of
  `localhost` or `127.0.0.1`.
- Without a phone, open **Continue without the phone**: it gives the direction for an ordinary compass, the height and the strength of the signal.

## See, keep and share the pictures

- **Images** shows the newest picture and the ones of today and yesterday. When pictures did not arrive, it says how many and when.
- **Watch the day in motion** plays the pictures of today, and can save them as a video.
- **Full screen** goes from one picture to the next. Tap the picture to zoom.
- **Download** saves the picture. On a phone it saves a smaller one, and the original is beside it, each with its size.
- **Share** opens the sharing menu of the phone at an address that starts with `https`. Elsewhere, download the picture and send it yourself.
- **At night** the clouds appear in light blue; the colour returns with the sun.
- Pictures are deleted by themselves after 2 days. To change it: **Settings → Keep pictures for**. A shorter time deletes the older pictures forever.

## When something is wrong

| What you see | What to do |
|---|---|
| **Weak signal** | Open **Antenna** and adjust it a little |
| **No signal** | Wait if it is raining hard; look for something new in front of the antenna; check the cable at both ends; align it again |
| **Receiver unplugged** | Plug it back into the USB port. The station goes on by itself |
| **In use by another program** | Close the other program that uses the receiver, then search again |
| **Station not answering** | Check that the station is on and in the same network |
| **The disk is almost full** | Press **Free up space** and choose a shorter time |
| **The colour pictures are turned off** | Press **Turn them on** |

## The Advanced mode

**Settings → Advanced mode** shows every screen, measurement and option. It changes nothing you set up, and the choice is kept by this browser only: another
person still sees the Simple mode. To come back, use the **Simple** side of the switch in the [menu](menu.md), or *Configuration → General*.
