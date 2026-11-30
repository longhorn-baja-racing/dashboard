# Firmware session fixtures

These files are copied byte for byte from the firmware repository, so the
dashboard reads exactly what the firmware writes and what its reference
decoder (`dev/tools/lbr_decode.py`) says about it.

- Source: `longhorn-baja-racing/firmware`, `dev/tests/fixtures/`
- Commit: `2829d1728f7b674060497df8a9f8bb786fb43303` (branch `esp32-development`,
  "Protocol v6: the 2027 electronics layout"), protocol version 6 (the "2027
  layout": the chassis IMU and orientation on the Central, wheel speed, shock
  position and brake temperature on each corner hub, fuel flow on the
  powertrain node, CAN at 1 Mbit/s)
- Format: protocol version 6, `.lbrlog` log format version 1 and lbr-csv
  version 1 (firmware `docs/protocol.md`, "Log format" and "CSV export")

| File | What it is | sha256 |
| --- | --- | --- |
| `session.lbr.hex` | golden session log (`.lbrlog` format), as hex | `1a4a50fdf71b0e05789da53cb229094ce2ccf93b0863b629182c973120702aeb` |
| `session.json` | the firmware's expected decode of `session.lbr`, record by record | `63253bd31a6b26cbe1aa31e6569320b43ad93044373fcd2a0030fd7072498b4e` |
| `session.csv` | the reference decoder's lbr-csv export of `session.lbr` | `4eda00e840c3ce4b98b0920ed10b426a3acd03ca31b8e437fe619a635e0e4388` |
| `can_capture.bin.hex` | 32 raw CAN frame records (22 bytes each), as hex | `68a57fac8c7ea56998098ccfd1b0d1fd4888aca3cd6a166627faa5aeb196b9b3` |
| `can_capture.json` | the firmware's expected decode of `can_capture.bin` | `a2eb8a1f3600764f9190932115d1cb569d46392d71b382f3ca14156297e60adb` |
| `catalog.json` | the signal catalog these were written with (hash 2463738625) | `0499c98545b65a46cb91abc0c843609be3563aa2ad49a0c27e04408508e434b7` |
| `stream_usb.bin.hex` | a captured USB live stream: boot ROM text, then two COBS-framed transport packets, as hex | `ffccd937c65006dd22863f256228f17bde595ad0528ed7d2cf2b7adb25bb5473` |
| `stream_usb.json` | the firmware's expected decode of `stream_usb.bin` (packets and `bad_frames`) | `cdbb22ae9521e4fd8f3cbff4929e9432f566aafbc84ce818f938be0907afdafb` |

The USB stream fixture was last changed in firmware commit
`f6f5c9b05ce071a0a25c49bbfeed2127f651dc4f` ("daq: put the four wheel hub nodes on
CAN"); its frames (driver input and powertrain data, heartbeats) decode the same
with the protocol 6 catalog, so it is unchanged. The live serial source
(`importers/serial_source.py`, `docs/serial-source.md`) is tested against it.

The binary files are stored as lowercase hex text, 32 bytes per line, so
every file here is plain text; `bytes.fromhex(path.read_text())` gives back the
firmware's bytes, and the checksums above are of those bytes (tests check
them). To get a real `session.lbr` to open in the dashboard:

```sh
python -c "import pathlib as p; p.Path('session.lbr').write_bytes(bytes.fromhex(p.Path('tests/fixtures/lbr/session.lbr.hex').read_text()))"
```

The session covers synced and unsynced samples, an unavailable (`NOT_FITTED`)
sample, a fault, heartbeats with error flags, a health record, a loss record, a
text record and a truncated tail. The CAN capture adds every frame kind the
Central logs: data frames with and without counters, unavailable fields,
events, time sync, commands, health pages, firmware update frames and an
extended frame.

`src/lbr_dashboard/importers/lbr_catalog_data.py` embeds `catalog.json` so the
packaged app needs no data files; a test keeps the two equal.

To update after the firmware fixtures change (from the dashboard checkout,
with the firmware checked out next to it):

```sh
for f in session.json session.csv can_capture.json catalog.json stream_usb.json; do
    cp ../firmware/dev/tests/fixtures/$f tests/fixtures/lbr/$f
done
for f in session.lbr can_capture.bin stream_usb.bin; do
    python -c "import sys; h = open(sys.argv[1], 'rb').read().hex(); print(*(h[i:i + 64] for i in range(0, len(h), 64)), sep='\n')" \
        ../firmware/dev/tests/fixtures/$f > tests/fixtures/lbr/$f.hex
done
sha256sum tests/fixtures/lbr/*.json tests/fixtures/lbr/*.csv
```

Then regenerate `lbr_catalog_data.py` from `catalog.json` (paste it between the
quotes of `CATALOG_JSON`), update the commit and checksums above and the
expectations in `tests/importers/test_lbr_csv.py` and
`tests/importers/test_lbrlog.py`. `.gitattributes` keeps every byte unchanged
on every platform.
