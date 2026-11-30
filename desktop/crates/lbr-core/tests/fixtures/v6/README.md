# Firmware fixtures, protocol version 6

Copied from `longhorn-baja-racing/firmware`, `dev/tests/fixtures/`, for
protocol version 6 (the 2027 layout), commit
`2829d1728f7b674060497df8a9f8bb786fb43303` (branch `esp32-development`). The firmware's codecs produce the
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
| `can_capture.bin` | `68a57fac8c7ea56998098ccfd1b0d1fd4888aca3cd6a166627faa5aeb196b9b3` |
| `can_capture.json` | `a2eb8a1f3600764f9190932115d1cb569d46392d71b382f3ca14156297e60adb` |
| `catalog.json` | `0499c98545b65a46cb91abc0c843609be3563aa2ad49a0c27e04408508e434b7` |
| `extended.csv` | `2d036457633227ea9bd6b8affb03d2d11396e70761faeeb15529aed96e395fa2` |
| `extended.json` | `bfebecb3c80e56591f631b470aafc815c797effa4a6f59d72c9fdf55983c5325` |
| `extended.lbr` | `26586745afaeaf6e0b3689abe6814b458de3dd6ce986542d0913b942d9d0249a` |
| `health.bin` | `34c2cf96dcb4515e9622766ace402ff7f13bad42a969f95ae4430822e4c662a4` |
| `health.json` | `c25cfa2bf593d28668deb3269627d371661d6d56d838a3de6a54cab273f10539` |
| `samples.bin` | `f0e40416b9829d2ed43cd489a12c3a57ce0fecbac1585678387aa7bd629a6ebc` |
| `samples.json` | `f17d101c62ac9345886d336b0f8d14767db06f84c568f6e5e4e899d6f3b0f047` |
| `session.csv` | `4eda00e840c3ce4b98b0920ed10b426a3acd03ca31b8e437fe619a635e0e4388` |
| `session.json` | `63253bd31a6b26cbe1aa31e6569320b43ad93044373fcd2a0030fd7072498b4e` |
| `session.lbr` | `1a4a50fdf71b0e05789da53cb229094ce2ccf93b0863b629182c973120702aeb` |
| `stream_usb.bin` | `ffccd937c65006dd22863f256228f17bde595ad0528ed7d2cf2b7adb25bb5473` |
| `stream_usb.json` | `cdbb22ae9521e4fd8f3cbff4929e9432f566aafbc84ce818f938be0907afdafb` |
