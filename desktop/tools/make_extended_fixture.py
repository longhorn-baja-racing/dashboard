#!/usr/bin/env python3
"""Build an extended .lbrlog fixture and its expected decodes.

The firmware's golden session.lbr has no car logic outputs, TICK records,
unknown record types, malformed records, garbage or time sync frames. This
script writes a log with all of them (built from session.lbr's records plus
new ones) and asks the firmware's reference decoder for the expected JSON and
CSV, so lbr-core is checked against it on those paths too.

Usage: make_extended_fixture.py FIRMWARE_REPO OUT_DIR
"""

import io
import json
import os
import struct
import sys
import zlib


def record(rtype, payload):
    head = struct.pack("<BBH", rtype, 0, len(payload)) + payload
    return b"\xa5\x5a" + head + struct.pack("<I", zlib.crc32(head) & 0xFFFFFFFF)


def can(t_us, can_id, data, flags=0):
    data = bytes(data)
    return record(4, struct.pack("<QIBB", t_us, can_id, flags, len(data)) + data.ljust(8, b"\0"))


def main():
    fw, out = sys.argv[1], sys.argv[2]
    sys.path.insert(0, os.path.join(fw, "dev", "tools"))
    import lbr_decode as ref

    fixtures = os.path.join(fw, "dev", "tests", "fixtures")
    cat = ref.Catalog(os.path.join(fixtures, "catalog.json"))
    base = open(os.path.join(fixtures, "session.lbr"), "rb").read()  # the firmware's binary
    # Keep every whole record of the golden log (drop its truncated tail).
    reader = ref.LogReader(base)
    recs = [(t, p) for _, t, p in reader]
    body = b"".join(record(t, p) for t, p in recs if t != 7)

    extra = b""
    extra += record(0x22, struct.pack("<QBBH", 2_600_000, 0, 1, 500))      # TICK start
    extra += record(0x20, struct.pack("<HBB", 3, 1, 0) + b"CVT/Ratio")      # KEY f32
    extra += record(0x20, struct.pack("<HBB", 4, 4, 0) + b"Alarm/Hot")      # KEY bool
    extra += record(0x22, struct.pack("<QBBH", 2_610_000, 1, 0, 0))        # TICK logic
    extra += record(0x21, struct.pack("<QHBI", 2_610_000, 3, 0, struct.unpack("<I", struct.pack("<f", 2.75))[0]))
    extra += record(0x21, struct.pack("<QHBI", 2_610_000, 4, 0, 1))
    extra += record(0x21, struct.pack("<QHBI", 2_620_000, 3, 8, 0))        # STALE
    extra += record(0x21, struct.pack("<QHBI", 2_620_000, 9, 0, 0x3F800000))  # unknown key
    extra += record(0x22, struct.pack("<QBBH", 2_630_000, 7, 0, 0))        # unknown tick kind
    extra += b"\x00garbage\xa5\x5a\x99junk"                                 # corrupt region
    extra += record(0x33, b"\x01\x02\x03")                                  # unknown type
    extra += record(2, b"\x01\x02")                                          # malformed SAMPLE
    ids = cat.ids
    extra += can(2_700_000, ids["time_sync"], [1, 0, 0, 0, 5, 2, 0, 0])
    extra += can(2_700_100, ids["time_follow_up"], [5, 1, 2, 3, 4, 5, 6, 7])
    extra += can(2_700_200, ids["command"], [1, 9, 8, 7, 6, 5, 4, 3])
    extra += can(2_700_300, ids["update_ctrl"], [1, 0xFF, 0, 0, 0, 0, 0, 0])
    extra += can(2_700_400, ids["update_data"], [3, 0, 0, 0, 0, 0, 0, 0])
    extra += can(2_700_500, ids["update_status_base"] + 2, [2, 0, 1, 4, 0, 0, 1, 0])
    extra += can(2_700_600, ids["update_status_base"] + 2, [6, 0, 2, 1, 0xDE, 0xAD, 0xBE, 0xEF])
    extra += can(2_700_700, 0x12345678, [1, 2, 3], flags=1)                  # extended id
    extra += can(2_700_800, 0x7EF, [1, 2])                                  # unknown id
    extra += can(2_700_900, ids["health_base"] + 16 * 2 + 3, [1, 2, 0, 0, 5, 0, 0, 0])
    extra += can(2_701_000, ids["health_base"] + 16 * 2 + 3, [1, 2, 9, 9, 5, 0, 0, 0])  # reserved set
    # A health-page CAN record cut short (20 of 22 bytes): malformed.
    extra += record(4, struct.pack("<QIBB", 2_701_100, ids["health_base"] + 16 * 2 + 3, 0, 8) + bytes(6))
    end = record(7, struct.pack("<QI", 9_000_000, 0))
    data = body + extra + end + b"\xa5\x5a\x06\x00\x10"                  # truncated tail

    os.makedirs(out, exist_ok=True)
    # Binary fixtures are kept as hex text in this repository.
    h = data.hex()
    with open(os.path.join(out, "extended.lbr.hex"), "w") as f:
        f.write("\n".join(h[i:i + 64] for i in range(0, len(h), 64)) + "\n")
    with open(os.path.join(out, "extended.json"), "w") as f:
        json.dump(ref.decode_log(cat, data), f, indent=1)
    buf = io.StringIO()
    ref.export_csv(cat, data, buf)
    open(os.path.join(out, "extended.csv"), "w", newline="").write(buf.getvalue())
    print("wrote", out)


if __name__ == "__main__":
    main()
