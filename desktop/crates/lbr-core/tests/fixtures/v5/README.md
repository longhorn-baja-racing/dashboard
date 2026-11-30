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
| `extended.csv` | `bd48886e4831f4550ffc44d69e45114e559b29c6c92847915c06b7ec6b204148` |
| `extended.json` | `7f920ecf202685da4c17baebb0c0bfabdc14b3413e3a64de41e6a3bcc6d9cf5a` |
| `extended.lbr` | `d47986145cf589e5f17251ffa6cb431559843f87544b5fe4db30cebabc5a963b` |
| `health.bin` | `371cce08e6cc82dddab328489410030f0250674aa8c89d2716ced546fd6cc886` |
| `health.json` | `1d0fda9744686c73d6442320aa4e575342b480a7b9e701d997235954086aa06d` |
| `samples.bin` | `60f33de67a54102fd2ff44d3813715f7e296377bef139d24211a71d599f50363` |
| `samples.json` | `8e54178d068f154c6b0829c13edb98ddc07d382e0a9d569c588ddb129958da8f` |
| `session.csv` | `e4ded04d60415d24d8ec9715949a5700e48abe3defd3f2da30d92e7aebd8801e` |
| `session.json` | `75ec542767c94008d1bb4795116cfca159eb6d579dde945a2e68dca828577c58` |
| `session.lbr` | `c2f5ddfeac1056e663d1a25077c88a4f1678801dee37baaac132c6acf518e113` |
| `stream_usb.bin` | `ffccd937c65006dd22863f256228f17bde595ad0528ed7d2cf2b7adb25bb5473` |
| `stream_usb.json` | `cdbb22ae9521e4fd8f3cbff4929e9432f566aafbc84ce818f938be0907afdafb` |

Kept after protocol 6: `tests/fixtures.rs` (`protocol_5_logs_still_open`) checks that
protocol 5 logs still open and export exactly as that firmware decoded them.
