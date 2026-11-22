# Requirements — antenna tools

Specialized module for antenna pointing and calibration.

## Configuration (registered data)

Geographic location of the station; latitude; longitude; altitude; antenna type; diameter; feed
characteristics; polarization; equipment used.

## Pointing

Satellite selection; azimuth calculation; elevation calculation; graphical visualization; orbital
information; estimated distance; elevation angle; signal history.

Use up-to-date orbital data and reliable sources. Consider visibility calculations and pointing
geometry.

## Pass prediction

For satellites that are not geostationary: rise, culmination and set over the station, maximum
elevation, azimuths, duration, direction of travel, sky path and Doppler shift of a frequency, within
a window, above a minimum elevation and a horizon mask; always labelled as estimates with the age of
the orbital data. Independent of any rotator, so a fixed antenna can plan by it; the scheduler and
tracking reuse it (implemented by task 208).

## Alignment assistant

Allows: (1) selecting the satellite; (2) entering the location; (3) calculating the pointing;
(4) viewing the angles; (5) monitoring the signal; (6) recording changes; (7) comparing results;
(8) identifying the best alignment found.

## Future evolution (prepare only)

Integration with antenna rotators, positioning motors, external controllers, and automatic tracking
systems.
