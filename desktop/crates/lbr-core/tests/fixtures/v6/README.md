# Firmware fixtures, protocol version 6

Copied from `longhorn-baja-racing/firmware`, `dev/tests/fixtures/`, for
protocol version 6 (the 2027 layout), catalog hash 468355421, commit
`012c0acb42caa7f701f2efc59d79822832490d0c` (branch `esp32-development`), which retired the
wheel hubs' shock position signals (`SHOCK_POS_*`). The first protocol 6
catalog (hash 2463738625, with them) stays bundled so its logs still open. The firmware's codecs produce the
binaries and the expected JSON; `session.csv` is its reference decoder's CSV
export. Binary files are stored as hex text (`NAME.hex`, 32 bytes per line), as
everywhere in this repository; the tests decode them. The sha256 below is of the
binary content.

`extended.lbr.hex`, `extended.json` and `extended.csv` are not firmware files: they
are built by `desktop/tools/make_extended_fixture.py` from `session.lbr` plus
extra records, and their expected outputs come from the firmware's reference
decoder (`dev/tools/lbr_decode.py`).

To update after a protocol change, copy the firmware's fixtures again, rerun
the script (from the repository root, with the firmware checked out next to
it), and run `cargo test -p lbr-core`:

```sh
python3 desktop/tools/make_extended_fixture.py ../firmware desktop/crates/lbr-core/tests/fixtures/v6
```

The protocol 5 fixtures in `../v5/` stay: `protocol_5_logs_still_open` checks
that logs written before this layout still open with their bundled catalog.

| File | sha256 |
| --- | --- |
| `can_capture.bin` | `0502974fd08e56eeb4fd9c7d7a0d5881b8d964499f8d9ad6d2c9da8c4db95e88` |
| `can_capture.json` | `c457f243a57e8bae710220c96974307875cb0d820326f3f915530cb7da76cffe` |
| `catalog.json` | `459642049f7d0bfa3ed5be26fb25cb2801d080f852d412107c40054d81cf247f` |
| `extended.csv` | `c357704ad653df040d5719f6e8eb22436bf380681b7ab216cc1a04f7671c9e2d` |
| `extended.json` | `90c5eb2ab2f092b60d49fa0235618f192373442572546e0399273e9bc781ed3e` |
| `extended.lbr` | `73966b1fd57dcc8ff7ed5ce3fe3497fe54b2112e7f2055e271b100badaaa4702` |
| `health.bin` | `34c2cf96dcb4515e9622766ace402ff7f13bad42a969f95ae4430822e4c662a4` |
| `health.json` | `c25cfa2bf593d28668deb3269627d371661d6d56d838a3de6a54cab273f10539` |
| `samples.bin` | `f0e40416b9829d2ed43cd489a12c3a57ce0fecbac1585678387aa7bd629a6ebc` |
| `samples.json` | `f17d101c62ac9345886d336b0f8d14767db06f84c568f6e5e4e899d6f3b0f047` |
| `session.csv` | `615148d13d5d0a4331a4e5febcb1332cd9a285a0c642f3853d9477c0e22f6aac` |
| `session.json` | `cbb8db298a6bc49150cbe76941b363c952dfec93c69c196ab4ee938290e60f08` |
| `session.lbr` | `7c635d5464c7605e29f130c3edadff18edc71b9ab71cb8e93fb971f0e5919c08` |
| `stream_usb.bin` | `ffccd937c65006dd22863f256228f17bde595ad0528ed7d2cf2b7adb25bb5473` |
| `stream_usb.json` | `cdbb22ae9521e4fd8f3cbff4929e9432f566aafbc84ce818f938be0907afdafb` |
