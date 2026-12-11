#!/usr/bin/env python3
"""Virtual direct touchscreen over /dev/uinput for the Tart Linux VM probes.

Created for the Linux touch work (docs/plans/linux-touch.md, patch 0158):
the guest compositor (Hyprland on the autologin seat) sees a real libinput
touchscreen, so taps, drags, long presses and two-finger pinches reach the
app as wl_touch exactly as on hardware. Stdlib only (ctypes ioctls).

Reads one command per line on stdin, prints `ready` once the device
exists and `done <line>` after each step:
  tap X Y | drag X1 Y1 X2 Y2 | hold X Y MS | pinch CX CY R1 R2 | quit
Coordinates map onto the guest output (1280x800, scale 1).
"""
import ctypes
import fcntl
import os
import struct
import sys
import time

EV_SYN, EV_KEY, EV_ABS = 0x00, 0x01, 0x03
SYN_REPORT = 0
BTN_TOUCH = 0x14A
ABS_X, ABS_Y = 0x00, 0x01
ABS_MT_SLOT, ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_TRACKING_ID = 0x2F, 0x35, 0x36, 0x39
INPUT_PROP_DIRECT = 0x01

X_MAX, Y_MAX = 1279, 799


def _iow(nr, size=4):
    return (1 << 30) | (size << 16) | (0x55 << 8) | nr  # _IOW('U', nr, int)


UI_SET_EVBIT = _iow(100)
UI_SET_KEYBIT = _iow(101)
UI_SET_ABSBIT = _iow(103)
UI_SET_PROPBIT = _iow(110)
UI_DEV_CREATE = 0x5501
UI_DEV_DESTROY = 0x5502


class UInput:
    def __init__(self, name="Delu VM Touchscreen"):
        self.fd = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
        for ev in (EV_SYN, EV_KEY, EV_ABS):
            fcntl.ioctl(self.fd, UI_SET_EVBIT, ev)
        fcntl.ioctl(self.fd, UI_SET_KEYBIT, BTN_TOUCH)
        for code in (ABS_X, ABS_Y, ABS_MT_SLOT, ABS_MT_TRACKING_ID,
                     ABS_MT_POSITION_X, ABS_MT_POSITION_Y):
            fcntl.ioctl(self.fd, UI_SET_ABSBIT, code)
        fcntl.ioctl(self.fd, UI_SET_PROPBIT, INPUT_PROP_DIRECT)
        absmax = [0] * 64
        absmin = [0] * 64
        for code in (ABS_X, ABS_MT_POSITION_X):
            absmax[code] = X_MAX
        for code in (ABS_Y, ABS_MT_POSITION_Y):
            absmax[code] = Y_MAX
        absmax[ABS_MT_SLOT] = 9
        absmax[ABS_MT_TRACKING_ID] = 65535
        absmin[ABS_MT_TRACKING_ID] = -1
        dev = struct.pack(
            "=80sHHHHI64i64i64i64i",
            name.encode(), 0x03, 0x1111, 0x2222, 1, 0, *(absmax + absmin + [0] * 64 + [0] * 64),
        )
        assert len(dev) == 1116, len(dev)
        os.write(self.fd, dev)
        fcntl.ioctl(self.fd, UI_DEV_CREATE)
        time.sleep(0.5)  # let libinput pick the device up

    def event(self, typ, code, value):
        os.write(self.fd, struct.pack("=qqHHi", 0, 0, typ, code, value))

    def report(self):
        self.event(EV_SYN, SYN_REPORT, 0)

    def slot_down(self, slot, tid, x, y):
        self.event(EV_ABS, ABS_MT_SLOT, slot)
        self.event(EV_ABS, ABS_MT_TRACKING_ID, tid)
        self.event(EV_ABS, ABS_MT_POSITION_X, x)
        self.event(EV_ABS, ABS_MT_POSITION_Y, y)
        self.event(EV_ABS, ABS_X, x)
        self.event(EV_ABS, ABS_Y, y)

    def slot_move(self, slot, x, y):
        self.event(EV_ABS, ABS_MT_SLOT, slot)
        self.event(EV_ABS, ABS_MT_POSITION_X, x)
        self.event(EV_ABS, ABS_MT_POSITION_Y, y)

    def slot_up(self, slot):
        self.event(EV_ABS, ABS_MT_SLOT, slot)
        self.event(EV_ABS, ABS_MT_TRACKING_ID, -1)

    def close(self):
        try:
            fcntl.ioctl(self.fd, UI_DEV_DESTROY)
        finally:
            os.close(self.fd)


def clamp(v, hi):
    return max(0, min(hi, int(round(v))))


def main():
    dev = UInput()
    print("ready", flush=True)
    next_id = 1
    for line in sys.stdin:
        parts = line.split()
        if not parts:
            continue
        cmd, args = parts[0], parts[1:]
        if cmd == "tap":
            x, y = clamp(float(args[0]), X_MAX), clamp(float(args[1]), Y_MAX)
            dev.slot_down(0, next_id, x, y); next_id += 1
            dev.event(EV_KEY, BTN_TOUCH, 1); dev.report()
            time.sleep(0.12)
            dev.slot_up(0); dev.event(EV_KEY, BTN_TOUCH, 0); dev.report()
        elif cmd == "hold":
            x, y = clamp(float(args[0]), X_MAX), clamp(float(args[1]), Y_MAX)
            dev.slot_down(0, next_id, x, y); next_id += 1
            dev.event(EV_KEY, BTN_TOUCH, 1); dev.report()
            time.sleep(float(args[2]) / 1000.0)
            dev.slot_up(0); dev.event(EV_KEY, BTN_TOUCH, 0); dev.report()
        elif cmd == "drag":
            x1, y1, x2, y2 = (float(a) for a in args[:4])
            dev.slot_down(0, next_id, clamp(x1, X_MAX), clamp(y1, Y_MAX)); next_id += 1
            dev.event(EV_KEY, BTN_TOUCH, 1); dev.report()
            for i in range(1, 9):
                t = i / 8.0
                dev.slot_move(0, clamp(x1 + (x2 - x1) * t, X_MAX), clamp(y1 + (y2 - y1) * t, Y_MAX))
                dev.report()
                time.sleep(0.06)
            dev.slot_up(0); dev.event(EV_KEY, BTN_TOUCH, 0); dev.report()
        elif cmd == "pinch":
            cx, cy, r1, r2 = (float(a) for a in args[:4])
            dev.slot_down(0, next_id, clamp(cx - r1, X_MAX), clamp(cy, Y_MAX)); next_id += 1
            dev.slot_down(1, next_id, clamp(cx + r1, X_MAX), clamp(cy, Y_MAX)); next_id += 1
            dev.event(EV_KEY, BTN_TOUCH, 1); dev.report()
            for i in range(1, 9):
                r = r1 + (r2 - r1) * (i / 8.0)
                dev.slot_move(0, clamp(cx - r, X_MAX), clamp(cy, Y_MAX))
                dev.slot_move(1, clamp(cx + r, X_MAX), clamp(cy, Y_MAX))
                dev.report()
                time.sleep(0.06)
            dev.slot_up(0); dev.slot_up(1)
            dev.event(EV_KEY, BTN_TOUCH, 0); dev.report()
        elif cmd == "quit":
            dev.close()
            print("done quit", flush=True)
            return
        else:
            print(f"unknown command: {line.strip()}", flush=True)
            continue
        print(f"done {line.strip()}", flush=True)


if __name__ == "__main__":
    main()
