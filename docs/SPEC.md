# PC Activity Scanner — product specification (SDD)

## Desktop redesign — acceptance

- [History](https://www.figma.com/design/tFi7I9A13clA93TxwIKqTC?node-id=52-10528)
  opens five aligned CPU, RAM, GPU, network and process I/O plots above a
  multi-resource app table. Default to the last hour. Never fill missing
  measurements with zeros. [Compare](https://www.figma.com/design/tFi7I9A13clA93TxwIKqTC?node-id=52-10695)
  automatically plots up to four measured leaders from the same query. Rank
  by CPU time by default, optionally by resident byte-seconds, mean GPU load,
  directional or combined network bytes, or read/write bytes. Use matching
  series colours and relative bars in each metric column. Flag partial coverage
  per value. A metric cell opens that application's chart for the same resource.
  Both views work without selection at 960×600 and 1440×900. Keep advanced
  analysis and custom comparison optional, with a return to automatic mode.
  In the manual tables keep search (Ctrl+F),
  sorting and selection controls outside the scrolling rows. History opens
  computer or application charts on a separate page. Compare pins removable
  selections even across filters, disables only unchecked boxes at eight,
  and opens a shared chart on explicit comparison of 2–8 applications.
  Back restores filter, order, scroll and selection. Respect metric-specific
  coverage, gaps, zoom and details. Never export a stale selection.
- Choose the resource independently of ranking. Contributions use all measured
  applications before filtering (CPU time, resident byte-seconds, directional
  or combined network bytes). A zero denominator is unknown. Show observed
  means, real CPU/RAM peaks, traffic volumes and rates, GPU mean, read/write
  I/O volumes, rates and peaks. Never substitute device counters for processes.
- Brush the overview or enter a local range (1 minute to 7 days, aligned to
  30 seconds) to re-query the ranking. Offer measured volume per graph step
  as well as speed for traffic and I/O. Support wheel zoom, pan, undo,
  event-time navigation, shared/split axes, hide/solo, additional panels,
  native or fixed units, auto/fixed limits, step, smoothing, follow, colours,
  fill, crosshair and legend. Save validated per-resource preferences. Never
  smooth across gaps or replace measured peaks and totals with display values.
  Offer peak navigation from recorded CPU, RAM and I/O peaks of visible series.
- Keep resource colours consistent across screens. Sensor trends compare like
  units only. Keep pause/resume available on every screen.
- [Settings](https://www.figma.com/design/tFi7I9A13clA93TxwIKqTC?node-id=34-4825)
  groups common controls by purpose with a short explanation next to each.
  Separate general, startup, recording, traffic and notifications with tabs;
  hide inactive alert configuration, summarize conditions in human terms and
  edit one condition at a time with explicit save/cancel. Preserve existing
  configuration, diagnostic access and deletion confirmation.

- Use the [desktop frames](https://www.figma.com/design/tFi7I9A13clA93TxwIKqTC)
  for the navigation, visual style, Overview, Processes and Sensors
  at 1440×900. At 960×600 keep all destinations reachable via a compact rail,
  with scrolling for wide tables and long content.
- Overview shows live CPU, GPU, memory and network cards, one minute of the
  selected resource and up to four measured leaders independent of process
  filters. Support separate RX and TX traces. Hover shows the time, value and
  leaders from one sample. Clicking the trace opens two minutes of application
  history around that sample, at 30-second resolution. Clicking a leader
  selects only the matching live process lifetime. The Processes shortcut
  sorts by the corresponding resource without changing saved columns.
  Missing readings are unknown; gaps and pauses must not be interpolated.
- Keep detailed metrics, history navigation/export, comparison selection,
  sensor freshness, alerts, diagnostics, pause and quit accessible. History
  groups resource charts with app activity. Only offer supported time ranges.

## Objective

A local desktop utility, written in Rust, that attributes resource consumption to running processes and allows the user to find expensive applications quickly. No cloud accounts, background uploads, or analytics.

## Supported platforms and data contracts

| Signal | Linux desktop | Windows desktop |
|---|---|---|
| Total CPU/RAM | `sysinfo` | `sysinfo` |
| Per-process CPU/RAM | Validated procfs stat/status | Native SystemProcessInformation (including VMs) |
| Total network RX/TX rate | `sysinfo::Networks` | `sysinfo::Networks` |
| Per-process RX/TX rate | NetHogs trace; opt-in, `pkexec`/root | Opt-in ETW TCP/UDP helper, UAC |
| Per-process bytes since started | Integrate each NetHogs frame once (estimate) | Observed ETW TCP/UDP byte deltas, process lifetime checked |
| Per-process GPU use | DRM fdinfo, NVIDIA pmon fallback (driver dependent) | PDH GPU Engine, maximum available engine across adapters |
| GPU memory | DRM fdinfo, NVIDIA pmon if exposed | PDH GPU Process Memory: dedicated/shared separately; reported WDDM accounting |

Linux CPU percentages are normalized across logical cores (100% = all logical CPU capacity). Network rate units are bytes/s, total bytes are accumulated **in the present app session**, not lifetime totals. The network backend may not attribute traffic to some processes. Unknown metrics must be represented as unknown, never as zero. Per-process network rates expire after seven seconds without a new NetHogs frame. GPU percentage reflects available vendor signals and is not directly comparable across drivers.

On Windows, process metrics, including minimal VM processes (`vmmem*`), use
`NtQuerySystemInformation` snapshots instead of handle-based sysinfo CPU/memory queries. Replace
matching PID rows; never add a second copy. `vmmemWSL` is displayed as
`WSL2 (vmmemWSL)`; other VMs retain their native names. RAM is host working-set
bytes; CPU is cumulative kernel+user time delta normalized across host logical
cores. This is VM-wide accounting, not per-distro or Linux-process accounting.
A new/reused PID or resume needs two readings before exposing CPU; native-query
failures preserve unknown metrics with a source status instead of false zero values.
Process lifetime identities use native creation time, with no elevation.

## User scenarios and acceptance criteria

1. **Live overview.** Open the app and see total CPU, used/total memory, total RX/TX rate and a sorted process table. The UI must remain responsive while sampling runs in worker threads.
2. **Explore usage.** Ctrl+F focuses search. Match original names, paths and
   PIDs before grouping same-name matches. Group by name on startup. Apply
   activity/network/CPU/RAM thresholds to the resulting rows or groups. Show
   removable filters; clearing thresholds preserves the query and list mode.
   Default columns include name, PID, CPU, RAM, GPU and network rates. Persist
   column choices, including optional I/O, memory details and session totals.
   Pin name and visible PID during horizontal scrolling. The process panel
   exposes path, metrics, verified parent, connections and application history.
   Same-name groups expand to members. The separate tree mode uses verified
   parent lifetimes; filtered or exited parents are not reinserted. Expanded
   CSV rows carry row_kind/depth and must not be double-summed. Sort by clicking
   any metric header and flip direction by clicking again. Export exactly the
   visible, sorted results to CSV without spreadsheet formula injection or
   overwriting existing files. Reuse filtered/sorted rows until the snapshot
   or view inputs change.
3. **Close-to-tray.** Settings include `close_to_tray`; if a tray is available, a close request hides the window without terminating sampling. The tray menu allows restoring the window or quitting explicitly. If the tray cannot initialize, closing terminates normally and the settings page explains why.
   Honor `start_hidden` only when the tray is available.
   A left double-click on this application's icon hides a visible, non-minimized
   window without stopping collection, regardless of `close_to_tray`. A hidden
   or minimized window is restored and focused. Use native Windows double-clicks;
   Linux StatusNotifier hosts must deliver two primary activations within 500 ms,
   consumed as a pair. A single activation never toggles. Right-click retains
   the menu; explicit Quit takes precedence over toggling. Events must wake
   hidden-window logic even when sampling is paused.
4. **Opt-in privileged network sampling.** Installing NetHogs is optional. Enabling it may open the system Polkit dialog; cancelling leaves metric unavailable and shows a diagnostic. A child monitor must be stopped when disabled or when exiting. No shell command interpolation.
5. **Configuration.** A background writer coalesces JSON preferences in the
   user's OS configuration directory. Replacement uses a unique temporary file
   in the same directory and preserves the previous file until replacement
   succeeds. Invalid polling intervals normalize to a safe default. GUI supports
   1, 2, 5 seconds. Missing policy with existing history or unreadable settings
   block recording, expiry and clear. Explicit recovery backs up an existing
   file, leaves recording disabled and applies seven-day retention.
6. **Predictable resource accounting.** Consume every queued NetHogs frame once, even when process polling is slower than its two-second capture period. Bound the pending queue at 256 frames; discard oldest frames on overflow and report the gap in metric status. Key totals by `(pid, UTC start, native creation token)` so same-second PID reuse cannot inherit session totals. NetHogs itself supplies only PID estimates: require a current exact lifetime and birth before the entire actual frame; young/unverified processes remain unknown. The collector retains at most 61 live samples spanning one minute. Persistent history uses 30-second weighted-average/peak buckets in a local SQLite database, independently of GUI repainting. Pause halts CPU/process collection; NetHogs/NVIDIA continue independently. On resume, global network speed uses the actual interval including the pause. Stopping NetHogs must not wait for helper exit on the GUI thread; callbacks from an old session cannot overwrite a newer session.
7. **No silent platform claims.** When the OS or driver does not provide a signal, show `—` plus a status explanation. Never derive per-PID network traffic from system-wide network traffic.
8. **Delivery.** GitHub Actions on each push to `main` runs formatting, lint, unit tests and builds on Windows and Linux with Rust 1.95.0. Linux also checks window startup/resizing with Xvfb. Normal pushes do not publish releases. Version tags matching Cargo.toml/Cargo.lock and a commit on main publish a numbered Latest release only after both builds pass, with release notes, ready-to-run Windows/Linux archives, standalone binaries and SHA256 checksums.

9. **Historical analysis.** History and Compare support 5/15/30-minute, 1/6/12/24-hour and weekly ranges, previous/next/Now navigation, application search/ranking and selected-application detail. Include exited apps. Compare up to eight apps. Render local time axes, hover values and missing-data gaps. Show observed coverage, not just the requested duration.
10. **History durability.** Capture on the collector thread through a bounded
    nonblocking recorder channel into a single SQLite worker, including hidden
    use. Initial/resume samples reset continuity. Changing retention or unrelated
    settings preserves it. Persist recording changes after worker acknowledgement.
    Use executable identity and per-lifetime network counter deltas; unknown,
    reset or interrupted counters must not be charged as zero or counted twice.
    Keep live monitoring usable after storage failures. Retry a failed batch
    at most twice, verify ambiguous commits and report lost intervals separately
    from queue drops. Expire data atomically. Enforce schema ownership/version
    checks and a 512-MiB main-database page limit. Preserve committed history
    across restart; orderly shutdown flushes with bounded waiting. Uncommitted
    data can be lost on failure.
11. **History export.** Export the selected loaded historical window separately from live CSV, with real UTC/local timestamps and metric coverage. Unknown values stay empty; names/paths remain formula-safe and filenames collision-free.

## Quality and security boundaries

- Read-only process monitoring; no monitored-process termination, file scanning, credential acquisition, keystroke capture, or network packet persistence.
- Persist application names/paths and resource aggregates locally with default 24-hour retention, optional 1/3/7-day retention and recording toggle. Keep raw snapshots in memory. Clearing saved history requires a separate confirmation; CSV export remains explicit.
- No telemetry or automatic internet communication from app code.
- System-wide totals include traffic from all active non-loopback network interfaces and may contain VPN / virtual interfaces (double counting possible).
- App requires a desktop session (Windows or Linux X11/Wayland with a tray implementation); WSL/headless support is not in scope.
- UI and tray do not require administrator privileges; network helpers are elevated separately. Optional Windows administrator login startup is explicit and requires a protected executable location.

## Test-first plan (TDD)

- Domain: formatting, missing data, sort direction, filter semantics, aggregation.
- Network: parse NetHogs rows and reject non-process records; combine duplicate PID rows.
- GPU: parse fdinfo and NVIDIA pmon responses; keep unknown states explicit.
- Accounting: deduplicate NetHogs frame sequence and isolate reused PIDs by `(pid, UTC start, native creation token)` and validate the whole frame interval.
- Settings: validate malformed interval, preserve close-to-tray across JSON serialization.
- Export: preserve column order, UTF-8 text, quoting, missing values; neutralize spreadsheet formulas and avoid filename collisions.
- CI: compilation and tests on Linux and Windows; emit release only after checks pass.

## Known limits / planned future work

- Longer-term rollups beyond the current bounded 1/3/7-day history and native runtime coverage.
- Signed releases and end-to-end tray tests in real desktop sessions.
- Linux vendor-dependent GPU interpretation and network interface selection.

A passing CI pipeline is necessary, not sufficient, for production-readiness. Desktop runtime smoke tests (especially permission prompts and tray on KDE GNOME and Windows Explorer) are required before claiming production readiness; a versioned release must state the checks actually completed.

## Supplementary resource measurements

Process I/O and physical device activity are independent sources. The detailed
process table can sort read/write throughput, and the overview lists individual
devices ordered by activity. Units are binary bytes (KiB/MiB) per second.
Linux process I/O uses storage-accounted read_bytes/write_bytes; Windows process
I/O includes file, network and device transfers. Neither assigns a PID's traffic
to a physical disk. Unknown sources, initial intervals, resets and gaps remain
unknown. New metrics use independent historical coverage and supplementary CSVs;
old intervals are not backfilled. Retention and the 512 MiB cap remain unchanged.

Process resident RAM is Linux VmRSS / Windows working set, not unique physical
memory. Windows PrivatePageCount is private commit (PSAPI PrivateUsage), not
swap. Linux RssFile+RssShmem is file/shmem-backed RSS, not exclusively shared
pages; VmSwap excludes shmem swap. Linux minflt/majflt and Windows combined
PageFaultCount are independent rates. Unknown CPU/RAM use Option throughout
collection, grouping, sorting, graphs, history coverage and CSV. Startup CPU
requires a second matching native lifetime; resident gauges may appear first.

Selected-process connections use Linux socket-inode ownership and Windows
IP Helper owner-PID TCP/UDP tables for IPv4/IPv6. A bounded worker refreshes only
the selected exact lifetime every two seconds; selection changes clear old rows.
The UI never executes these OS queries. Remote UDP endpoints appear only when
the source exposes them. No per-connection byte counters, DNS or payload capture.

Logical CPU usage comes from the same background sysinfo refresh as host CPU.
If system or network initialization fails, report the error and retry off the
GUI thread without recording empty samples. Linux boot-time lookup failures
must not substitute epoch zero for process identity. Keep loopback excluded
even when interface names are supplied as native OS strings.
Each logical processor is 0..100%; their mean is shown alongside host CPU, with
possible rounding/sampling differences. Process CPU remains normalized across
all host logical processors. The grid virtualizes rows and caps snapshots at
4096 logical processors, disclosing a truncated count. Initial/resume/gap values
are unknown. Per-core persistence is intentionally omitted to keep storage bounds;
the existing bounded host CPU chart remains available.

Thermal sampling runs on a separate five-second worker with at most 256 rows.
The «Датчики» tab groups identified sensors by component, keeps unknown
sensors separate and distinguishes temperatures from transition counters.
Linux uses named hwmon/thermal sensors and deduplicated Intel thermal transition
counters, when exported. Windows uses labelled PDH ACPI-zone Kelvin values and
existing NVIDIA temperature/explicit thermal flags. ACPI zones are not called
CPU temperature. NVIDIA generic hardware slowdown is not thermal evidence.
Unavailable/unsupported values stay unknown; stale snapshots are hidden after
12 seconds. No automatic driver/tool installation or elevation. Sensors use
only OS and installed driver APIs, without CLI, server or companion software.

Acceptance criteria for [«Датчики»](https://www.figma.com/design/tFi7I9A13clA93TxwIKqTC?node-id=52-10286):

- The tab is reachable at 960×600. A long list scrolls; hovering a sensor
  reveals its full name, identifier and source. Overview does not duplicate it.
- Ctrl+F focuses search. Match CPU model, names, groups, IDs, sources and
  units without regard to case. Reveal matching rows in collapsed groups temporarily.
  Clearing search restores group choices. Filter drive activity by device
  name or ID. Preserve the table query across visits to the comparison view.
- Show CPU, GPU, RAM and drives vertically with values and inline trends
  immediately. Keep a separately scrollable column with one labelled usage
  bar per logical processor and show the mean only for a complete, valid set.
  Put comparison in a separate view with explicit add/remove actions for up
  to four same-unit readings. Keep other
  groups conditional. Classify by source/driver or hardware identifier, never
  free-form label. ACPI stays in zones even when the label mentions CPU.
- Each component starts expanded. Clicking its header toggles the entire
  component for the session, including CPU frequencies and logical CPU bars
  or drive activity. Preserve independent group choices across tab changes.
- The CPU header shows the model. Keep the full model, driver endpoint, PCI
  address and channel ID available on hover. The summary prioritizes one CPU
  temperature, power, utilization and mean logical clock, when available.
  Distinguish the driver's CPU clock from the OS mean. Keep other readings
  under «Ядра и датчики», and individual clock rows in numeric processor order.
- Discover topology on the collector. Group OS threads by package and core on
  Linux, or by Windows CPU sets when a single processor group and NUMA node
  have a complete mapping. When uncertain, retain the individual readings
  and omit the physical grid. Never pair neighboring thread numbers by guess.
- Opening the core grid shows each core's mean thread utilization and reported
  frequency or range. Each value requires all of that core's threads. Hovering
  lists them and highlights their bars. Only a unique, explicit package/core
  temperature may populate its tile. Keep package, CCD and zone values separate.
  Closing the grid or filtering does not change recording or alert evaluation.
- With more than four GPU readings, keep reported thermal flags visible and
  prioritize loads and vendor temperatures. «Другие датчики GPU» exposes
  the remaining channels. Include hidden readings in group peaks and search.
- Readings include device identity, units, current, minimum, mean,
  maximum and a trend for the last 60 consecutive sensor samples. Reset on
  missing readings, identity/source/unit changes or gaps >12 s. Start new
  collector trends after a skipped sensor poll. No per-repaint samples.
- Clicking a measured row opens its graph. Changing units starts a new
  selection. A fifth reading cannot displace an existing line. Mark selected
  rows in the table and keep each remaining line's color after removal.
  Search below the chart filters only available additions. Span the actual
  number of polls; snap the cursor to one poll for all values. Right-align
  shorter trends and display «—» for missing points.
- Accept Linux hwmon fan, voltage, frequency and power channels with native
  scales and NVMe/drivetemp readings. Windows queries storage temperature
  descriptors, processor frequency and WDDM adapter data. AMD ADL PMLog
  exposes explicitly supported channels only. Its CPU temperature, power
  and clock belong to the CPU even when routed through Radeon. Keep GPU,
  VRAM and SoC voltages separate from CPU voltage. NVIDIA uses NVML from
  the installed driver. No third-party monitor or privileged helpers.
  Supplement temperatures with current collector CPU, RAM and disk metrics.
- Configurable CPU/GPU/RAM/storage temperature rules and highlight use the
  group maximum in °C. In the unfiltered list show this current maximum
  and its sensor even in collapsed headers. Expose the source and lowest
  enabled temperature threshold on hover. Repeated collector ticks on one
  sensor sample cannot satisfy dwell. Missing/stale observations break continuity.
- Show °C to one decimal, missing values as «—», and distinguish waiting for
  the first sample from a fresh sample with no temperatures. Preserve actual
  zero counts. Events are interval counts, never °C or active throttle flags.
- A sample aged exactly 12 s remains visible. Any greater age, including during
  pause without pointer movement, hides stale values until a fresh snapshot
  arrives. Age sensor readings separately from live CPU bars and disk activity.


Notification rules are explicitly enabled in settings; desktop delivery is a
separate opt-in. They evaluate raw collector snapshots independently of GUI
filters, with bounded state/journal/queues, dwell duration and monotonic cooldown.
Unknown values and gaps interrupt confirmation. A revision preserves disable /
re-enable transitions between samples. Events contain observed metric, threshold,
process lifetime and interval, not a diagnosis of a slowdown. See ALERTS.md.
Normal shutdown signals workers and polls completion without blocking GUI, with
a two-second fallback deadline. Driver CLI helpers have own-process parent-death
protection; the documented Windows spawn-to-job assignment race remains.
