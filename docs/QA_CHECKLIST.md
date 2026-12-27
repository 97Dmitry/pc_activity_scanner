# Manual acceptance / production smoke-test checklist

This project is not declared production-ready until the following pass on actual machines and the results are recorded in a release issue.

## Build / startup
- [ ] Compare navigation, Overview, Processes and Sensors against the Figma reference at 1440×900 and
  resize to 960×600. Check icon rail tooltips, scrolling, pause/resume,
  events, quit, process filters, CSV and settings toggles.
- [ ] With no GPU data, check for a dash and no synthetic line. Pause and
  resume: verify the minute graph does not connect across the gap.
- [ ] Hover an earlier spike and check the time, value and four leaders at
  960×600. Click the sample and verify its two-minute history window. Switch
  RX/TX; verify separate rankings and a clear explanation when app traffic
  is unavailable. Verify that a reused PID cannot select the new process.
- [ ] Request a week with one day retained; verify dates and partial coverage.
- [ ] Windows 11 x64 clean user profile, no development tools: packaged `.exe` launches normally, icon visible.
- [ ] Kubuntu (Plasma + Wayland) on a non-root account: Linux binary launches, renders Cyrillic font, loads processes.
- [ ] No crash on an empty/default config, invalid JSON settings or unavailable network backend.
- [ ] CPU usage and memory of scanner itself remain within an acceptable budget at 1-second sampling.

## Process accounting
- [ ] CPU % across processes is normalized against all logical cores and reasonable against Task Manager / `top`.
- [ ] RAM usage matches one known process within OS accounting differences (resident vs. working set).
- [ ] Total network RX/TX rates move during a large download and approach zero when idle.
- [ ] Linux NetHogs (if installed): enabling prompts for authentication; denial does not freeze the UI.
- [ ] Linux capture from a user-writable build is denied; the root-owned installed binary is accepted.
- [ ] Linux NetHogs disabled: elevated helper actually exits, no stale per-process measurements remain.
- [ ] Linux NetHogs: force-close the GUI and verify the privileged helper terminates its NetHogs child after stdin EOF.
- [ ] Linux NetHogs: terminate NetHogs unexpectedly and verify UI reports collector unavailable instead of silently keeping old values.
- [ ] Linux NetHogs enabled: e.g. browser download has plausible per-PID rates; exported session totals do not jump every repaint.
- [ ] GPU load on integrated/optional NVIDIA GPU visible when driver provides per-process data; otherwise `—` rather than a fake 0.
- [ ] No leaked helper processes after quit; no noticeable growth in memory over a 4-hour idle session.

## UI / preferences
- [ ] Search by executable name, PID and path, including international text.
- [ ] With grouping enabled, search a child PID and a path shared by only one same-name process; only matching processes contribute to the result.
- [ ] At 960×600, navigation and status stay visible; settings scroll; basic/detailed tables and context-menu copying work.
- [ ] Open Processes from a RAM or TX card. Check descending sort even with
  that column hidden. Scroll both axes: header, name and visible PID stay pinned.
  Resize a column, restart and verify the chosen column set. Use Ctrl+F and
  remove active filters without clearing the query or changing the tree mode.
- [ ] Follow a leader to its process panel. Check confirmed parent, connections,
  path pasted into another app and application history for matching paths.
- [ ] Empty search results explain how to reset filters; first startup and pause show clear status.
- [ ] Sort all 20 detailed columns ascending/descending; unknown metrics stay at the bottom.
- [ ] Toggle filters and name grouping while processes enter/exit; no crash or flickering.
- [ ] Change polling 1/2/5 seconds; reload persisted settings after restart.
- [ ] Close-to-tray ON: window hides and sampling continues; restore menu reopens; Quit terminates.
- [ ] Start hidden with a tray; verify restore. Without a tray, the same saved
  preference must open a visible window.
- [ ] Close-to-tray OFF: window close exits the app; no invisible background process remains.
- [ ] With either setting, double-click the tray icon to hide, then restore and
  focus. Check minimized restore, continued sampling, single click, right-click
  menu and Quit on Windows and a Linux host forwarding primary activations.
- [ ] Tray unavailable: app still exits on close; settings provide a useful message.
- [ ] Pause and resume with process churn; no spurious spikes.
- [ ] Pause on Settings, hide and restore via the tray, then resume from
  History. Notifications, completed exports and Quit must still be handled.
- [ ] NetHogs at 5-second polling: all two-second frames contribute to session totals. A pause longer than 8.5 minutes reports dropped frames; totals are then incomplete estimates.
- [ ] Rapidly disable/re-enable NetHogs: UI stays responsive and old helper errors/EOF do not clear the new session.
- [ ] Export twice rapidly: both CSVs exist. Verify UTF-8 Cyrillic, delimiter, sorting, CSV escaping and Excel formula safety.

## Persistent history / analytics
- [ ] Observe graphs across multiple 15-second background refreshes; data does not disappear and scroll position stays stable.
- [ ] At 960×600 and larger, axes/ticks remain readable; drag either direction to zoom (min 60s), verify ranking/CSV share the range, then reset to one hour.
- [ ] A fresh profile shows live resources and an honest empty history; points appear as recording proceeds.
- [ ] Record for over a minute, exit normally, restart and verify stored points/applications remain.
- [ ] Without selecting any rows, check the five synchronized history lanes
  and application table. Compare opens with up to four CPU-time leaders.
  Switch to RAM, GPU, directional traffic and I/O. Narrow the period and check
  order, plotted series, bars and CSV against that same interval. Test empty
  and partial coverage, zero totals and manual override. Click each value and
  confirm the matching application and resource open.
- [ ] Jump to a recorded CPU/RAM/I/O peak with smoothing enabled, undo, then
  hide the highest series and repeat. No peak jump for GPU or traffic.
- [ ] 5/15/30-minute, 1/6/12/24-hour and weekly ranges and Earlier/Later/Now select the displayed window; exited apps remain inspectable.
- [ ] Ranking identifies executables with equal names/different paths, and distinguishes CPU contribution from observed-time CPU average.
- [ ] Select an app, inspect CPU/RAM/GPU/network/I/O plots, compare up to eight apps, change metrics and search.
- [ ] Switch CPU/RAM contribution, mean and peak. Check directional and combined
  traffic volume/rate; filtering must not change shares. Check zero totals.
- [ ] Brush the overview, pan with secondary drag, wheel-zoom and undo. Verify
  custom local ranges, event navigation and ranking/CSV boundaries.
- [ ] Split, hide, solo and restore series. Add a second panel; change units,
  limit, step, smoothing and colours. Restart and verify per-resource options.
  Check volume with partial coverage and gaps; peaks and CSV stay unsmoothed.
- [ ] At 960×600 and 1440×900 scroll a long app list to the end. Search and
  sorting stay visible, filtering resets the scroll without clearing selections.
  Remove a filtered-out app from the footer. Ctrl+F focuses search. Compare
  requires two apps. Back from the chart restores selection, scroll and filters.
- [ ] Settings opens on General. Check startup (Windows), history, traffic and notification tabs.
  Disabled alerts hide conditions. Edit or add one condition, cancel, then
  reopen and save; verify only saved values reach the collector after restart.
- [ ] Check eight apps consecutively without reopening the picker. Verify rows
  stay in place during loading, a ninth is disabled, and unchecking one allows
  a replacement. Verify the chart and CSV reflect the final selection.
- [ ] Hover reports actual bucket times/values; default CPU/GPU axis stays 0–100; offline, unknown and partial intervals are not bridged.
- [ ] Pause/resume (including rapid toggles), hidden window and Settings do not misattribute or interrupt intended recording.
- [ ] Disable recording, browse existing history, set 1/3/7-day retention, and confirm clear; cancel preserves data.
- [ ] With an isolated seven-day profile, simulate missing or malformed
  settings. Check recording, automatic expiry and clear stay blocked. Recover
  explicitly and check backup contents, recording off and seven-day retention.
- [ ] Toggle tray settings and change retention while sampling. Verify no lost
  interval. Simulate a transient write failure on test data, check retry adds
  the batch once and permanent loss is distinguished from queue drops.
- [ ] Export a historical result; query timestamps, coverage, unknown blanks, spreadsheet text protection and distinct filenames are correct.
- [ ] Unwritable/invalid/locked database shows an error while live processes remain available; second history writer is handled safely.
- [ ] Long synthetic 12-hour fixtures/reopen/query tests pass; a real overnight 12-hour session remains a separate acceptance check.

## Security / delivery
- [ ] Windows: enable per-app ETW capture, accept/cancel UAC, check real TCP/UDP traffic and historical byte totals; disabled/unavailable intervals remain unknown.
- [ ] Windows: IPv4/IPv6 loopback runtime smoke passes in CI; real browser downloads remain a separate desktop check.
- [ ] Windows: disable capture and close GUI while UAC is pending; late confirmation must not leave an active capture session.
- [ ] Windows: lost ETW events/helper failure show unavailable, and stale callbacks cannot overwrite a newer capture session.
- [ ] Windows: configure/remove ordinary login startup, re-query state, sign out/in, verify interactive UI and one task per user.
- [ ] Windows: from Downloads, explicit elevated setup creates a protected managed copy and Highest task; no manual folder steps. Cancel UAC and recover without disabled controls.
- [ ] Managed install pins source hash, rejects tampering/reparse/unrelated markers; repeat same version and retarget a new version while old managed EXE runs.
- [ ] Fresh and migrated profiles offer visible full monitoring; Enable/Skip/Retry/explicit Disable persist coherently and never distribute global traffic across apps.
- [ ] Settings show functional controls, storage and recovery paths. Raw CLIXML
  and driver/backend details appear in Diagnostics with Copy. Errors preserve
  actual startup state and usable recovery.
- [ ] CPU contribution value is readable for 0%, partial and full bars at 960×600.
- [ ] Windows: move portable EXE, re-query stale task, repair/downgrade/remove it; unrelated task collisions fail closed.
- [ ] Windows: alternate UAC credentials do not change task principal; standard user cannot select automatic Highest.
- [ ] Windows: inspect icon in Explorer/shortcut/taskbar/tray at 100/125/150/200% DPI, dark/light taskbar; no generic EXE icon.
- [ ] Windows: unsupported or missing GPU counters continue showing `—`; available PDH counters use the busiest engine and separate memory classes.
- [ ] No outbound telemetry or background updates; no logs containing packet payloads or private window content.
- [ ] All Actions jobs pass for each release SHA; binary artifacts download and launch.
- [ ] Release uses a version tag matching Cargo.toml/Cargo.lock, includes both platform archives and standalone binaries with SHA256 checksums, and appears as Latest. Release notes disclose known limits and completed checks; code signing remains planned.

## Clipboard

- [ ] Windows/Linux: copy a process path and diagnostic report; paste into
  another application and verify the exact text, including Cyrillic.
- [ ] Select ordinary label text and press Ctrl+C; paste outside the app.
- [ ] Paste external text into the process search field with Ctrl+V.

## Windows virtual machines / WSL2

- [ ] Without elevation, running WSL2 appears as WSL2 (vmmemWSL), with host
  working-set RAM comparable to Get-Process and CPU responding to Linux load.
- [ ] Sorting/filtering/grouping and history include one VM row, not duplicate
  sysinfo/native rows. Other vmmem machines are not labelled WSL2.
- [ ] VM start/exit, PID reuse, pause/resume and native query failure reset
  CPU baselines; missing data do not silently become measured zeros.

## Extended resources / stage 1

- [ ] Compare process I/O with the same OS counter source, not physical disk
  totals; Windows includes non-file I/O. First sample/reset/pause are unknown.
- [ ] Compare separate device read/write and busy/idle with OS tools; do not
  sum partition and whole-device activity or infer PID-to-disk attribution.
- [ ] Sort process I/O both ways, inspect unknown group members, export live
  rows and historical supplementary metrics with independent coverage.
- [ ] Open a pre-extension history database through the application; previous
  rows survive and new metrics stay absent in old intervals.

## Extended resources / stage 2

- [ ] On multi-GPU Windows, compare GPU% with the busiest engine, not sum of
  engine percentages; compare reported dedicated/shared values separately.
- [ ] Missing counter, protected PID, driver reset, process exit/reuse and
  pause/resume yield unknowns; no stale GPU values or invented idle zeros.
- [ ] Historical GPU% uses the maximum member, supplemental GPU memory keeps
  independent coverage; verify CSV blanks for unavailable metrics.

## Extended resources / stage 3

- [ ] Group disclosure uses a drawn triangle (no missing-font square); clicking
  either the triangle or name expands/collapses. Single processes have no square.
- [ ] Expand/collapse a same-name group, sort members and search one PID/path;
  group totals include only matching members. Unknown member stays unknown.
- [ ] Switch to tree: equal names never imply parenthood. Exit/reuse a parent
  PID; child becomes a root rather than attaching to a newer process.
- [ ] A filtered-out parent is not inserted as an unmatched search result;
  siblings respect the selected sort. Rapid repaint reuses the row cache.
- [ ] CSV preserves visible hierarchy, row_kind and depth; summaries are
  explicitly distinguishable from process rows. Export does not freeze UI.

## Extended resources / stage 4

- [ ] Compare same-source resident and private commit separately; shared pages
  do not become unique physical totals. Do not label commit as actual swap.
- [ ] First Windows VM sample already has measured RAM and unknown CPU; the
  second gives normalized CPU. Other VMs retain their own names.
- [ ] Protected/unavailable CPU/RAM render — and blank CSV; ascending and
  descending sorts put unknowns last. Unknown group member preserves unknown.
- [ ] Linux file/shmem RSS, VmSwap and minor/major fault rates preserve missing
  fields; Windows page faults are explicitly combined.
- [ ] Historical CPU/RAM coverage is independent; query/export and chart gaps
  match. Existing schema3 databases migrate without losing old measurements.

## Extended resources / stage 5

- [ ] Select an individual process and open Connections: TCP/UDP, IPv4/IPv6,
  addresses/ports and TCP state match OS ownership; Windows UDP remote is —.
- [ ] Exit/reuse selected PID and switch selection rapidly: no previous
  lifetime's rows survive; protected source reports unavailable/partial data.
- [ ] Pause, close the connection window, resume; GUI remains responsive and
  no reverse DNS or external requests occur. Large lists remain virtualized.
- [ ] On Linux, a newly started process remains network-unknown until a whole
  observed NetHogs frame belongs after its birth; session totals never inherit
  the previous same-second PID lifetime.

## Extended resources / stage 6

- [ ] Logical processor count and changing values match the OS; compare the
  displayed mean with host CPU and keep process CPU normalization unchanged.
- [ ] Check a many-core host or synthetic vector: compact scrolling grid only
  lays out visible rows, and first/pause/resume values are unknown, not zeros.

## Extended resources / stage 7

- [ ] On «Датчики» at 960×600, 1366×768 and 1440×900, check all four primary
  groups without clicks, one bar per logical CPU (16 visible) and independent
  scrolling on both sides.
- [ ] On a Ryzen APU, verify the CPU model, temperature, power, utilization
  and mean clock on the first screen. Hover for the full model, Radeon source
  and PCI address. Check that CPU rows and chart labels use short names.
- [ ] Open «Ядра и датчики». Compare counts and thread assignments with the OS,
  including non-adjacent siblings. Hover a core and check the right-hand
  highlights, arithmetic mean and clock range. Expand logical clocks and check
  numeric order, individual graphs and the separate AMD CPU clock.
- [ ] Check an incomplete topology, a missing thread sample and a missing
  clock. Keep available values; unknowns stay «—». Verify Linux `coretemp`
  package/core matches, duplicate IDs and a system with only package or CCD
  temperatures. No per-core temperature is inferred from those readings.
- [ ] On a hybrid GPU host expand «Другие датчики GPU». Check GPU, VRAM and
  SoC volts, where supported, and verify they never appear as CPU voltage.
  Verify the peak includes hidden channels and thermal flags remain visible.
- [ ] Collapse CPU and storage using their headers. Check that CPU bars,
  frequencies, thermal events and drive activity disappear. Switch tabs,
  return and expand each group independently. Restart with all groups open.
- [ ] At 960×600 and 1440×900 use Ctrl+F to find a collapsed channel by name,
  CPU model, PCI address, source, ID, group and unit. Check mixed case, no
  matches and drive IDs.
  Click a reading, return, clear the query and check the original group state.
- [ ] Compare the current group maximum, its sensor and source against the
  individual readings, also when collapsed. Check the lowest enabled °C
  threshold, disabled alerts and the independent historical maximum column.
- [ ] In «Сравнить датчики» filter the candidate list, add four lines and try
  a fifth. Remove a line, refill its slot and check remaining colors in the
  legend and table. Switch units and lose a channel.
- [ ] Hover first/last samples and a short series next to a longer one. Check
  values for the same poll, «—» before the short series starts, and flat lines.
  Verify min/mean/max reset after a lost or replaced source and roll over after
  60 samples. Skip a sensor poll in the collector and check host alignment.
- [ ] Pause without moving the pointer. Check the graph, table, CPU bars and
  drive activity expire after their respective 12 s deadlines. Resume and
  verify fresh readings and colors for channels still present.
- [ ] Compare WDDM, AMD PMLog, PDH frequency and PhysicalDrive readings with
  available hardware; check Linux hwmon units and cpufreq. Verify °C alerts
  and highlighting, including missing readings and repeated collector ticks.
- [ ] Verify component groups, sensor labels and °C units;
  ACPI zones stay separate from CPU. Check waiting, unavailable and stale states.
  Unavailable/unsupported/analog-with-unknown-unit inputs remain unknown.
- [ ] Compare NVIDIA temperature with the same native tool. Only explicit
  thermal slowdown flags produce current thermal state; generic power-related
  hw_slowdown, high temperature and low frequency never do.
- [ ] Linux thermal counters deduplicate package/core aliases, start unknown,
  reset on gaps/resets and show new transitions rather than current throttling.
- [ ] Missing driver or stale snapshot clears values; a stalled driver must
  not block GUI or collector. Sensor sampling starts no external program.


## Extended resources / stage 8

- [ ] Legacy/new settings leave rules and desktop delivery off. Configure one
  rule, verify metric units, duration/cooldown and persistence after restart.
- [ ] Confirm an event includes process/metric/threshold/interval without a
  diagnosis. Growth without decrease resets after a drop and after an event.
- [ ] Pause/resume, missing metrics, repeated snapshot, PID reuse and rapid
  off/on between ticks never advance pending dwell. Same settings save keeps it.
- [ ] In-app toast/journal works without a desktop service. Desktop queue is
  bounded and shows errors/loss; disable cancels queued and active unaccepted jobs.
  An already OS-accepted request may remain according to desktop policy.
- [ ] Quit remains responsive while collector/delivery acknowledge shutdown;
  owned notification icon/HWND are cleaned before normal close. Actual desktop
  appearance, tray and clipboard remain manual acceptance checks.
