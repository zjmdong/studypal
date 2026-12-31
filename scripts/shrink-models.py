#!/usr/bin/env python3
"""Stores the large float32 weights of ONNX models as float16.

Each one gets a Cast back to float32, which ONNX Runtime folds while it loads the model, so
the calculation itself stays in float32. Needs nothing beyond Python.
  shrink-models.py <in.onnx> <out.onnx>
"""
import struct
import sys

FLOAT, FLOAT16 = 1, 10
SMALLEST = 1024  # weights with fewer values stay as they are


def varint(n):
    out = bytearray()
    while n > 127:
        out.append(n & 127 | 128)
        n >>= 7
    return bytes(out + bytes([n]))


def read_varint(data, at):
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 127) << shift
        shift += 7
        if byte < 128:
            return value, at


def fields(data):
    """Yields (number, value, the field's own bytes)."""
    at = 0
    while at < len(data):
        start = at
        key, at = read_varint(data, at)
        kind = key & 7
        if kind == 0:
            value, at = read_varint(data, at)
        else:
            size, at = read_varint(data, at) if kind == 2 else ({1: 8, 5: 4}[kind], at)
            value = data[at : at + size]
            at += size
        yield key >> 3, value, data[start:at]


def field(number, value):
    if isinstance(value, int):
        return varint(number << 3) + varint(value)
    return varint(number << 3 | 2) + varint(len(value)) + value


def halve(tensor):
    """The float16 tensor and its original name, or None if it should stay as it is."""
    parts = list(fields(tensor))
    kind = next((v for n, v, _ in parts if n == 2), 0)
    raw = next((bytes(v) for n, v, _ in parts if n in (9, 4) and not isinstance(v, int)), b"")
    if kind != FLOAT or len(raw) < 4 * SMALLEST:
        return None
    values = struct.unpack(f"<{len(raw) // 4}f", raw)
    if max(map(abs, values)) > 65504:
        return None
    name = next((bytes(v) for n, v, _ in parts if n == 8), b"")
    kept = b"".join(own for n, _, own in parts if n not in (2, 4, 8, 9))
    half = struct.pack(f"<{len(values)}e", *values)
    return kept + field(2, FLOAT16) + field(8, name + b"/half") + field(9, half), name


def cast(name):
    to = field(1, b"to") + field(3, FLOAT) + field(20, 2)
    return field(1, name + b"/half") + field(2, name) + field(3, name + b"/cast") + field(4, b"Cast") + field(5, to)


def constant(node):
    """The same for a weight that a Constant node holds: the new node and the weight's name."""
    parts = list(fields(node))
    if not any(n == 4 and v == b"Constant" for n, v, _ in parts):
        return None
    name = next(bytes(v) for n, v, _ in parts if n == 2)
    out, done = [], None
    for number, value, own in parts:
        if number == 5:
            inner = []
            for n, v, o in fields(value):
                if n == 5 and (done := halve(v)):
                    o = field(5, done[0])
                inner.append(bytes(o))
            own = field(5, b"".join(inner))
        out.append(field(2, name + b"/half") if number == 2 else bytes(own))
    return (b"".join(out), name) if done else None


def shrink_graph(graph):
    casts, rest, names = [], [], set()
    for number, value, own in fields(graph):
        done = halve(value) if number == 5 else None
        if done:
            casts.append(field(1, cast(done[1])))
            names.add(done[1])
            own = field(5, done[0])
        elif number == 1 and (done := constant(value)):
            names.add(done[1])
            own = field(1, done[0]) + field(1, cast(done[1]))
        rest.append((number, value, own))
    # Old models also list their weights as inputs.
    kept = [own for n, v, own in rest if not (n == 11 and next(bytes(x) for f, x, _ in fields(v) if f == 1) in names)]
    return b"".join(casts + kept), len(names)


def main(source, target):
    data = memoryview(open(source, "rb").read())
    out, count = [], 0
    for number, value, own in fields(data):
        if number == 7:
            graph, count = shrink_graph(value)
            own = field(7, graph)
        out.append(bytes(own))
    with open(target, "wb") as file:
        file.write(b"".join(out))
    print(f"{source}: {len(data)} -> {sum(map(len, out))} bytes, {count} weights")


if __name__ == "__main__":
    main(*sys.argv[1:])
