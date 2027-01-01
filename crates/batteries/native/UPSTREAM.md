# Where this comes from

The device drivers of BatteryHub, https://github.com/krisgfx9/Wireless-Device-Battery-Monitor,
commit c46ba83205b33097d26b7e22fb43f7fad679c5ec, under the GNU General Public License v3 (`LICENSE`).
Some of them are ported from HaloBattery, under the MIT license (`THIRD_PARTY_NOTICES.txt`).
HeadsetControl itself is not part of Bar.

Everything in `drivers/` and the headers next to this file are unchanged copies. Only `bridge.cpp` is ours.
To update: copy the files again, and compare the order of the drivers in `bridge.cpp` with `src/devices.cpp`.
