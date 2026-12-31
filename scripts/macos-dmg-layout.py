#!/usr/bin/env python3
"""Writes the window layout of a mounted disk image, as Finder would store it.
Finder itself needs a permission for scripts, and is not always there on build machines.
Usage: macos-dmg-layout.py /Volumes/StudyPal"""
import ctypes, plistlib, struct, sys
from pathlib import Path

ICONS = {"StudyPal.app": (180, 170), "Applications": (480, 170)}
# Out of the way for people who let Finder show hidden files.
ICONS |= {name: (100 + 150 * i, 700) for i, name in enumerate((".background", ".VolumeIcon.icns", ".DS_Store", ".fseventsd"))}
SIZE = (660, 432)  # The picture is 400 high, the title bar 32.


def alias(path):
    """The classic alias record in which Finder keeps the background picture."""
    cs = ctypes.CDLL("/System/Library/Frameworks/CoreServices.framework/CoreServices")
    cs.GetHandleSize.restype = ctypes.c_long
    cs.GetHandleSize.argtypes = [ctypes.c_void_p]
    ref, handle = ctypes.create_string_buffer(80), ctypes.c_void_p()
    if cs.FSPathMakeRef(str(path).encode(), ref, None) or cs.FSNewAlias(None, ref, ctypes.byref(handle)):
        raise OSError(f"no alias for {path}")
    return ctypes.string_at(ctypes.cast(handle, ctypes.POINTER(ctypes.c_void_p))[0], cs.GetHandleSize(handle))


def blob(data):
    return b"blob" + struct.pack(">I", len(data)) + data


def plist(**values):
    return blob(plistlib.dumps(values, fmt=plistlib.FMT_BINARY))


def store(records):
    """One leaf in Finder's file format: a buddy allocator with a B-tree in it."""
    records = sorted(records, key=lambda r: (r[0].lower(), r[1]))
    leaf = struct.pack(">II", 0, len(records))
    for name, key, value in records:
        leaf += struct.pack(">I", len(name)) + name.encode("utf-16-be") + key + value
    assert len(leaf) <= 4096
    tree = struct.pack(">IIIII", 2, 0, len(records), 1, 4096)
    # Blocks 0, 1, 2: this table, the tree and its leaf. An address ends in the size as a power of two.
    table = struct.pack(">II", 3, 0) + struct.pack(">256I", 2048 | 11, 32 | 5, 4096 | 12, *[0] * 253)
    table += struct.pack(">IB4sI", 1, 4, b"DSDB", 1)
    for power in range(32):
        free = [1 << power] if 6 <= power <= 10 or 13 <= power <= 30 else []
        table += struct.pack(f">I{len(free)}I", len(free), *free)
    data = bytearray(8192)
    for at, part in ((0, struct.pack(">4sIII", b"Bud1", 2048, 2048, 2048)), (32, tree), (2048, table), (4096, leaf)):
        data[at : at + len(part)] = part
    return struct.pack(">I", 1) + data


disk = Path(sys.argv[1])
look = dict(viewOptionsVersion=1, backgroundType=2, backgroundImageAlias=alias(disk / ".background/background.png"),
            backgroundColorRed=1.0, backgroundColorGreen=1.0, backgroundColorBlue=1.0,
            gridOffsetX=0.0, gridOffsetY=0.0, gridSpacing=100.0, arrangeBy="none", showIconPreview=True,
            showItemInfo=False, labelOnBottom=True, textSize=16.0, iconSize=128.0, scrollPositionX=0.0, scrollPositionY=0.0)
window = dict(ShowStatusBar=False, ShowToolbar=False, ShowTabView=False, ShowSidebar=False, ShowPathbar=False,
              ContainerShowSidebar=False, SidebarWidth=0, WindowBounds="{{200, 200}, {%d, %d}}" % SIZE)
records = [(".", b"bwsp", plist(**window)), (".", b"icvp", plist(**look)), (".", b"vSrn", b"long" + struct.pack(">I", 1)),
           (".", b"icvl", b"type" + b"icnv")]
records += [(name, b"Iloc", blob(struct.pack(">IIIHH", *at, 0xFFFFFFFF, 0xFFFF, 0))) for name, at in ICONS.items()]
(disk / ".DS_Store").write_bytes(store(records))
