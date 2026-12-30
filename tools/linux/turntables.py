"""Makes a turntable without hardware, as the kernel's drivers present real ones, and plays with it.

    sudo python3 tools/linux/turntables.py santroller|wireless|gamepad|ps3

`cargo run -p djc-input --example monitor` prints what the game sees of it. Needs only Python and `modprobe uinput`.
"""

import fcntl
import os
import struct
import sys
import time

SYN, KEY, ABS = 0, 1, 3
CREATE, DESTROY, SETUP, ABS_SETUP = 0x5501, 0x5502, 0x405C5503, 0x401C5504
SET_EVENT, SET_KEY, SET_ABS = 0x40045564, 0x40045565, 0x40045567

# Names from linux/input-event-codes.h. X and Y are the way the kernel calls them on an Xbox controller.
A, B, X, Y, LB, RB, SELECT, START, MODE, L3, R3 = 304, 305, 307, 308, 310, 311, 314, 315, 316, 317, 318
PLATTER_BUTTONS = range(0x2C0, 0x2C6)
LX, LY, LT, RX, RY, RT, ACROSS, DOWN = 0, 1, 2, 3, 4, 5, 16, 17


def axis(code, low, high, fuzz=0, flat=0):
    return code, low, high, fuzz, flat


STICKS = [axis(c, -32768, 32767, 16, 128) for c in (LX, LY, RX, RY)]
CROSS = [axis(ACROSS, -1, 1), axis(DOWN, -1, 1)]
XPAD = ([A, B, X, Y, LB, RB, SELECT, START, MODE, L3, R3], [*STICKS, axis(LT, 0, 255), axis(RT, 0, 255), *CROSS])
SONY = ([A, B, X, Y, SELECT, START, MODE, *PLATTER_BUTTONS],
        [axis(LX, 0, 255, 0, 15), axis(LY, 0, 255, 0, 15), axis(RX, 0, 1023, 0, 63), axis(RY, 0, 1023, 0, 63), *CROSS])
# Name, vendor, product, version. The first two digits of Santroller's version are the kind of device.
KINDS = {
    "santroller": ("Santroller", 0x1209, 0x2882, 0x0800, XPAD),
    "wireless": ("Xbox 360 Wireless Receiver", 0x045E, 0x02A1, 0x0114, XPAD),
    "gamepad": ("Microsoft Xbox One pad", 0x045E, 0x02EA, 0x0301, XPAD),
    "ps3": ("RedOctane DJ Hero", 0x12BA, 0x0140, 0x0111, SONY),
}


class Device:
    def __init__(self, name, vendor, product, version, parts):
        keys, axes = parts
        self.file = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
        for kind in (KEY, ABS):
            fcntl.ioctl(self.file, SET_EVENT, kind)
        for key in keys:
            fcntl.ioctl(self.file, SET_KEY, key)
        for code, low, high, fuzz, flat in axes:
            fcntl.ioctl(self.file, SET_ABS, code)
            fcntl.ioctl(self.file, ABS_SETUP, struct.pack("HHiiiiii", code, 0, 0, low, high, fuzz, flat, 0))
        fcntl.ioctl(self.file, SETUP, struct.pack("HHHH80sI", 3, vendor, product, version, name.encode(), 0))
        fcntl.ioctl(self.file, CREATE)

    def send(self, *events, then=0.1):
        for kind, code, value in [*events, (SYN, 0, 0)]:
            os.write(self.file, struct.pack("llHHi", 0, 0, kind, code, value))
        time.sleep(then)

    def close(self):
        fcntl.ioctl(self.file, DESTROY)
        os.close(self.file)


def say(text):
    print(text, flush=True)


def play(kind, d):
    ps3 = kind == "ps3"
    rest = 128 if ps3 else 0
    # `xpad` turns the axes for up and down around with `~`.
    middle = [(ABS, LX, rest), (ABS, LY, 128), (ABS, RX, 512), (ABS, RY, 512)]
    d.send(*(middle if ps3 else [(ABS, LY, -1), (ABS, RX, 900), (ABS, RY, -1)]), then=1.5)
    say("green")
    # A deck with a receiver also puts the number of a platter button into a trigger.
    more = {"ps3": (KEY, PLATTER_BUTTONS[0]), "wireless": (ABS, LT)}.get(kind)
    for down in (1, 0):
        d.send((KEY, A, down), *([(*more, down)] if more else []))
    say("platter by 1, 2, -3, then still")
    for v in (1, 2, -3, 0):
        d.send((ABS, LX, rest + v), then=0.02)
    time.sleep(0.1)
    say("crossfader to one side")
    d.send((ABS, RX, 1023) if ps3 else (ABS, RY, -32768))
    say("down")
    d.send((ABS, DOWN, 1))
    d.send((ABS, DOWN, 0))
    say("3000 changes of red at once, then blue stays down")
    for i in range(3000):
        d.send((KEY, B, i & 1), then=0)
    d.send((KEY, B, 0), (KEY, Y if ps3 else X, 1), then=0.5)
    say("unplugged")


def main():
    if len(sys.argv) != 2 or sys.argv[1] not in KINDS:
        raise SystemExit(__doc__)
    kind = sys.argv[1]
    device = Device(*KINDS[kind])
    try:
        play(kind, device)
    finally:
        device.close()


if __name__ == "__main__":
    main()
