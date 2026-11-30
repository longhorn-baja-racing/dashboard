# LBR Telemetry (desktop)

A fast telemetry viewer for the Longhorn Baja Racing car: open SD card logs,
stream live from the car over USB serial, WiFi, TCP/Ethernet or UDP, and
replay a run on line graphs, a 3D car, strain, gauges and GPS views.

It is a [Tauri](https://tauri.app) app: a small Rust core does all decoding
and storage, and a TypeScript/React UI draws it (uPlot for graphs, three.js
for the 3D car). This folder is a rewrite of the Python dashboard in the
repository root, which is unchanged.

## Run it

Install [Rust](https://rustup.rs) and [Node.js](https://nodejs.org) (20 or
newer). On Linux also install WebKitGTK 4.1 (Arch: `webkit2gtk-4.1`, Debian/Ubuntu:
`libwebkit2gtk-4.1-dev`) and libudev; Windows needs nothing extra (WebView2 ships
with Windows 10/11).

```sh
cd desktop
npm install
npm run tauri dev       # the desktop app, with hot reload
npm run tauri build     # installers in target/release/bundle
```

`npm run dev` alone serves the UI in a browser with fictional JavaScript data,
for UI work without Rust.

## Try it without the car

- **Demo** in the toolbar generates a 10 minute session encoded exactly like
  the firmware's logs (heartbeats, events, car logic outputs, a short
  rear-right IMU fault).
- **Connect > Demo** streams the same kind of data live, through the real
  packet decoder.
- Write a demo log to disk and time the decoder:
  `cargo run --release -p lbr-core --example synth -- demo.lbrlog 1200`

All of this data is fictional.

## Using it

- **Sources.** *Open log* reads `.lbrlog` files (also drop one on the window).
  *Connect* offers USB serial (921600 baud, read-only: nothing is ever sent to
  the car), WiFi (the Central's access point: live stream on TCP 5760, and a
  list of SD card logs to download over HTTP), TCP for any other host, and UDP
  (the cockpit link broadcasts on 47801). *Record* saves a live stream as an
  `.lbrlog` that replays like an SD card log; lost packets are marked, not
  filled in.
- **Replay.** The timeline at the bottom replays the session at the speed the
  log was recorded, using its timestamps (Space plays and pauses; 0.1x to 8x).
  Click or drag it to set the time; Shift+drag pans the visible window, and
  scrolling zooms. Every view follows the replay time, or the mouse while it
  hovers over a graph. With a live source, **LIVE** follows the newest data.
- **Line graphs.** Click a signal to plot it (Shift+click: right axis) or drag
  it onto either half of the graph. Scroll to zoom, drag to zoom to a range,
  double-click to fit, click to set the time. *Stats* shows min/max/mean over
  the visible window.
- **Views with slots.** The + menu adds a *3D car*, *Strain*, *Gauges* or
  *GPS trace* tab. Each view reads named slots (roll, steering, FL hub accel
  X, ...). *Auto* fills them from the catalog names; drag a signal onto a slot
  to change one, or drag a whole group from the sidebar (for example
  `corner_fl`) onto the view to fill every slot it matches.
  - *3D car*: the car drives over an estimated terrain (see below), with
    body roll and pitch, steering, an acceleration vector and vertical load
    arrow at every hub, hub articulation, brake temperature on the discs,
    pedals and a g-g plot. Camera presets follow the car. The current car
    has no shock travel sensors; a log that has one per corner (older
    catalogs' `SHOCK_POS_*`, meters, shown in mm) drives the suspension
    travel.
  - *Strain*: every strain channel (unit microstrain or a `STRESS_n` /
    `STRAIN_n` name) as a color-scaled grid with sparklines, or placed on a
    top view of the car where each sensor is mounted. Any number of sensors
    works. Double-click a sensor to label it.
  - *Gauges*: engine and CVT RPM, speed, pedals, steering, CVT ratio, fuel
    flow, temperatures, wheel speeds and the cockpit battery.
  - *GPS trace*: the path driven, in meters from the first fix, colored by
    speed, with the car at the replay time. There is no map.
- **Events** lists firmware log lines, events and faults; click one to jump
  to it. **Session** shows the SESSION record, configuration and an integrity
  report (corrupt regions, truncation, dropped records, lost packets).
- **Export CSV** writes the open log as lbr-csv, byte for byte what the
  firmware's `lbr_decode.py csv` writes.

### Derived signals

`derived/...` channels are computed when a session loads (and as live data
arrives). All of them are estimates:

- Roll, pitch and yaw of the chassis: from the chassis IMU's orientation
  quaternion (`CHASSIS_QUAT_*`, the IMU's own sensor fusion) when the log
  has it. Older logs, and every wheel hub, use the IMU instead: a
  complementary filter of the gyro and a low-passed accelerometer. There
  the chassis accelerometer has the car's own acceleration (from the speed
  and yaw rate) removed first, so corners do not read as body roll, and yaw
  is integrated gyro and drifts. Each hub's roll and pitch relative to the
  chassis approximate suspension articulation.
- `derived/terrain/*`, the ground the 3D view draws: the path from speed
  (GPS, the car logic's speed, or else a front wheel speed with an assumed
  0.29 m tire radius) integrated along the yaw, elevation from the low-passed chassis pitch
  (leaking back over 20 s, so only local relief remains), and the bump
  height under each front wheel from its hub accelerometer. It is good over
  the tens of meters the view shows, not as a map.

They assume sensor X forward, Y left, Z up; the firmware leaves mounting
transforms to session metadata that is not defined yet.

## Layout

```
desktop/
  crates/lbr-core/   Rust: catalog, record and CAN decoding, log recovery,
                     live stream framing, columnar session store, queries,
                     derived signals, lbr-csv export, synthetic data
  src-tauri/         Rust: the app shell (commands, live sources, WiFi logs)
  src/               TypeScript UI (backend/, components/, views/, lib/)
  tools/             scripts that build test fixtures
```

## Correctness

`crates/lbr-core` follows the firmware's reference decoder
(`dev/tools/lbr_decode.py`) record for record. `cargo test -p lbr-core` checks
it against the firmware's golden fixtures (copied in
`crates/lbr-core/tests/fixtures/v6/`, protocol 6): samples, health records,
the CAN capture, the session log, the USB stream and the CSV export all match
the firmware's expected output exactly. `extended.lbr` adds car logic outputs,
TICK records, unknown and malformed records, garbage and every special CAN
frame; its expected output comes from the reference decoder
(`tools/make_extended_fixture.py`). Logs written with the protocol 4 and 5
catalogs are read too (the protocol 5 fixtures stay in `fixtures/v5/` to check
it); a log with an unknown catalog needs that firmware's `catalog.json` next
to it.

On a development laptop a 20 minute log (64 MB, 5.5 million samples) loads in
about one second and takes about 100 MB of memory.
