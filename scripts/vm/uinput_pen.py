#!/usr/bin/env python3
"""Virtual pen tablet over /dev/uinput for the Tart Linux VM probes.

Created for the Linux pen work (docs/plans/linux-touch.md, patch 0159):
the guest compositor (Hyprland on the autologin seat) sees a real libinput
tablet tool, so hover/tip/barrel events reach the app as zwp_tablet_tool_v2
exactly as on hardware. Stdlib only (ctypes-free ioctl layer, same as
uinput_touch.py).

Reads one command per line on stdin, prints `ready` once the device
exists and `done <line>` after each step:
  hover X Y | move X Y | tip X Y | tipdown X Y | tipup | barrel X Y |
  eraser X Y | out | quit
Coordinates map onto the guest output (1280x800, scale 1).
"""
import fcntl
import os
import struct
import sys
import time

EV_SYN, EV_KEY, EV_ABS = 0x00, 0x01, 0x03
SYN_REPORT = 0
BTN_TOOL_PEN = 0x140
BTN_TOOL_ERASER = 0x141
BTN_TOUCH = 0x14A
BTN_STYLUS = 0x14B
BTN_STYLUS2 = 0x14C
ABS_X, ABS_Y, ABS_PRESSURE, ABS_DISTANCE, ABS_TILT_X, ABS_TILT_Y = 0x00, 0x01, 0x18, 0x19, 0x1A, 0x1B

X_MAX, Y_MAX = 1279, 799


def _iow(nr, size=4):
    return (1 << 30) | (size << 16) | (0x55 << 8) | nr  # _IOW('U', nr, int)


UI_SET_EVBIT = _iow(100)

# _IOW('U', 4, struct uinput_abs_setup): per-axis min/max/resolution. The
# legacy uinput_user_dev has no resolution field, and libinput ignores
# tablet devices whose axes report resolution 0 ("missing tablet
# capabilities: resolution"), so resolution is set here per axis.
UI_ABS_SETUP = (1 << 30) | (28 << 16) | (0x55 << 8) | 4


def abs_setup(code, minimum, maximum, resolution):
    # struct uinput_abs_setup { __u16 code; __u16 pad; struct input_absinfo }
    # input_absinfo { __s32 value, minimum, maximum, fuzz, flat, resolution }
    return struct.pack("=HH6i", code, 0, 0, minimum, maximum, 0, 0, resolution)
UI_SET_KEYBIT = _iow(101)
UI_SET_ABSBIT = _iow(103)
UI_DEV_CREATE = 0x5501
UI_DEV_DESTROY = 0x5502


class UInputPen:
    def __init__(self, name="Delu VM Pen"):
        self.fd = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
        for ev in (EV_SYN, EV_KEY, EV_ABS):
            fcntl.ioctl(self.fd, UI_SET_EVBIT, ev)
        for code in (BTN_TOOL_PEN, BTN_TOOL_ERASER, BTN_TOUCH, BTN_STYLUS, BTN_STYLUS2):
            fcntl.ioctl(self.fd, UI_SET_KEYBIT, code)
        for code in (ABS_X, ABS_Y, ABS_PRESSURE, ABS_DISTANCE, ABS_TILT_X, ABS_TILT_Y):
            fcntl.ioctl(self.fd, UI_SET_ABSBIT, code)
        absmax = [0] * 64
        absmin = [0] * 64
        absmax[ABS_X] = X_MAX
        absmax[ABS_Y] = Y_MAX
        absmax[ABS_PRESSURE] = 2047
        absmax[ABS_DISTANCE] = 100
        absmax[ABS_TILT_X] = absmax[ABS_TILT_Y] = 255
        absmin[ABS_TILT_X] = absmin[ABS_TILT_Y] = -255
        for code, lo, hi, res in (
            (ABS_X, 0, X_MAX, 100),
            (ABS_Y, 0, Y_MAX, 100),
            (ABS_PRESSURE, 0, 2047, 1),
            (ABS_DISTANCE, 0, 100, 1),
            (ABS_TILT_X, -255, 255, 1),
            (ABS_TILT_Y, -255, 255, 1),
        ):
            fcntl.ioctl(self.fd, UI_ABS_SETUP, bytearray(abs_setup(code, lo, hi, res)))
        dev = struct.pack(
            "=80sHHHHI64i64i64i64i",
            name.encode(), 0x03, 0x056A, 0x00F0, 1, 0, *(absmax + absmin + [0] * 64 + [0] * 64),
        )
        assert len(dev) == 1116, len(dev)
        os.write(self.fd, dev)
        fcntl.ioctl(self.fd, UI_DEV_CREATE)
        time.sleep(0.5)  # let libinput pick the device up
        self.tool = None  # BTN_TOOL_PEN or BTN_TOOL_ERASER while in proximity
    def event(self, typ, code, value):
        os.write(self.fd, struct.pack("=qqHHi", 0, 0, typ, code, value))

    def report(self):
        self.event(EV_SYN, SYN_REPORT, 0)

    def move(self, x, y, pressure=0):
        self.event(EV_ABS, ABS_X, x)
        self.event(EV_ABS, ABS_Y, y)
        self.event(EV_ABS, ABS_PRESSURE, pressure)
        self.event(EV_ABS, ABS_DISTANCE, 0 if pressure else 50)

    def enter(self, tool, x, y):
        if self.tool is not None and self.tool != tool:
            self.event(EV_KEY, self.tool, 0)
        if self.tool != tool:
            self.event(EV_KEY, tool, 1)
            self.tool = tool
        self.move(x, y)
        self.report()

    def leave(self):
        if self.tool is not None:
            self.event(EV_KEY, BTN_TOUCH, 0)
            self.event(EV_ABS, ABS_PRESSURE, 0)
            self.event(EV_KEY, self.tool, 0)
            self.tool = None
            self.report()

    def close(self):
        try:
            fcntl.ioctl(self.fd, UI_DEV_DESTROY)
        finally:
            os.close(self.fd)


def clamp(v, hi):
    return max(0, min(hi, int(round(v))))


def main():
    dev = UInputPen()
    print("ready", flush=True)
    for line in sys.stdin:
        parts = line.split()
        if not parts:
            continue
        cmd, args = parts[0], parts[1:]
        if cmd == "quit":
            dev.leave()
            dev.close()
            print("done quit", flush=True)
            return
        if cmd == "out":
            dev.leave()
        elif cmd in ("hover", "move"):
            x, y = clamp(float(args[0]), X_MAX), clamp(float(args[1]), Y_MAX)
            dev.enter(BTN_TOOL_PEN, x, y)
        elif cmd == "tip":
            x, y = clamp(float(args[0]), X_MAX), clamp(float(args[1]), Y_MAX)
            dev.enter(BTN_TOOL_PEN, x, y)
            dev.event(EV_KEY, BTN_TOUCH, 1)
            dev.move(x, y, pressure=1024)
            dev.report()
            time.sleep(0.15)
            dev.event(EV_KEY, BTN_TOUCH, 0)
            dev.move(x, y)
            dev.report()
        elif cmd == "tipdown":
            x, y = clamp(float(args[0]), X_MAX), clamp(float(args[1]), Y_MAX)
            dev.enter(BTN_TOOL_PEN, x, y)
            dev.event(EV_KEY, BTN_TOUCH, 1)
            dev.move(x, y, pressure=1024)
            dev.report()
        elif cmd == "tipup":
            dev.event(EV_KEY, BTN_TOUCH, 0)
            dev.move(0, 0)
            dev.report()
        elif cmd == "barrel":
            x, y = clamp(float(args[0]), X_MAX), clamp(float(args[1]), Y_MAX)
            dev.enter(BTN_TOOL_PEN, x, y)
            dev.event(EV_KEY, BTN_STYLUS, 1)
            dev.report()
            time.sleep(0.15)
            dev.event(EV_KEY, BTN_STYLUS, 0)
            dev.report()
        elif cmd == "eraser":
            x, y = clamp(float(args[0]), X_MAX), clamp(float(args[1]), Y_MAX)
            dev.enter(BTN_TOOL_ERASER, x, y)
            dev.event(EV_KEY, BTN_TOUCH, 1)
            dev.move(x, y, pressure=1024)
            dev.report()
            time.sleep(0.15)
            dev.event(EV_KEY, BTN_TOUCH, 0)
            dev.move(x, y)
            dev.report()
        else:
            print(f"unknown command: {line.strip()}", flush=True)
            continue
        print(f"done {line.strip()}", flush=True)


if __name__ == "__main__":
    main()
