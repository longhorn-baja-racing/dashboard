# Firmware fixtures, protocol version 5

Copied from `longhorn-baja-racing/firmware`, `dev/tests/fixtures/`,
at commit `9ae097679cd5db5d87d78ca310f348dd622451a7` (main, "Protocol v5: sample
counters where they fit"). The firmware's codecs produce the binaries and the
expected JSON; `session.csv` is its reference decoder's CSV export. Binary files
are stored as hex text (`NAME.hex`, 32 bytes per line), as everywhere in this
repository; the tests decode them. The sha256 below is of the binary content.

`extended.lbr.hex`, `extended.json` and `extended.csv` are not firmware files: they
are built by `desktop/tools/make_extended_fixture.py` from `session.lbr` plus
extra records, and their expected outputs come from the firmware's reference
decoder (`dev/tools/lbr_decode.py`).

To update after a protocol change, copy the firmware's fixtures again, rerun
the script, and run `cargo test -p lbr-core`.

| File | sha256 |
| --- | --- |
| `can_capture.bin` | `20e340bf0b4d0c3170fef78329b2b3c709179b22ef935e1dad097df5b395800e` |
| `can_capture.json` | `e444403c540fdc41f79fb1b99fe659b710c572a0d4f553b6b9189ff5aafb2572` |
| `catalog.json` | `dba749348cea0160d4ac821137ba79d82dd564762eb48b4fc49fb21ceb4f6b1f` |
| `extended.csv` | `614e9678e164eddd14697f2406e0cab91e28c4524a86b0360dc0caf87a0554a9` |
| `extended.json` | `9c89aca60f89fba395c75defe1afcd23bdd387c4883f19cb4675064f8e3e0d27` |
| `extended.lbr` | `debeb72bd2580540ef54d18d594393c83b9ddca55855021d94a8e60a645d1834` |
| `health.bin` | `371cce08e6cc82dddab328489410030f0250674aa8c89d2716ced546fd6cc886` |
| `health.json` | `1d0fda9744686c73d6442320aa4e575342b480a7b9e701d997235954086aa06d` |
| `samples.bin` | `60f33de67a54102fd2ff44d3813715f7e296377bef139d24211a71d599f50363` |
| `samples.json` | `8e54178d068f154c6b0829c13edb98ddc07d382e0a9d569c588ddb129958da8f` |
| `session.csv` | `e4ded04d60415d24d8ec9715949a5700e48abe3defd3f2da30d92e7aebd8801e` |
| `session.json` | `75ec542767c94008d1bb4795116cfca159eb6d579dde945a2e68dca828577c58` |
| `session.lbr` | `c2f5ddfeac1056e663d1a25077c88a4f1678801dee37baaac132c6acf518e113` |
| `stream_usb.bin` | `ffccd937c65006dd22863f256228f17bde595ad0528ed7d2cf2b7adb25bb5473` |
| `stream_usb.json` | `cdbb22ae9521e4fd8f3cbff4929e9432f566aafbc84ce818f938be0907afdafb` |
