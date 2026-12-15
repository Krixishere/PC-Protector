# PC Protector

[**Download for Windows x64**](https://github.com/Krixishere/PC-Protector/releases/latest/download/PC-Protector-Setup.exe) · [Standalone EXE](https://github.com/Krixishere/PC-Protector/releases/latest/download/PC-Protector.exe) · [**Releases**](https://github.com/Krixishere/PC-Protector/releases) · [**Contributors**](https://github.com/Krixishere/PC-Protector/graphs/contributors)

PC Protector is a native Rust desktop app for Windows 10 and 11 (x64). Its English interface uses Win32 controls, GDI text and GDI+ vector graphics. It monitors system performance, saves readings for crash analysis and includes memory and temporary file tools. It has no antivirus or malware scanning features.

![PC Protector dashboard with sample readings](previews/overview.png)

[Chart inspection](previews/inspection.png) · [Diagnostics](previews/diagnostics.png) · [Profiles](previews/profiles.png) · [Cleanup](previews/cleanup.png) · [General settings](previews/settings.png) · [Monitoring](previews/monitoring.png) · [Alerts](previews/alerts.png) · [Credits](previews/credits.png)

## Install and update

Download the installer or standalone app from the [latest release](https://github.com/Krixishere/PC-Protector/releases/latest). Both executables are unsigned. The release includes SHA-256 checksums and license notices.

1. If an earlier copy is running, quit it from the system tray.
2. Run `PC-Protector-Setup.exe`. Select **Start PC Protector in the system tray when I sign in** to enable background monitoring. On a new installation, startup is off and the desktop shortcut is selected. You can change both choices in Setup.
3. Open **PC Protector** from Start. Double-clicking its tray icon brings the dashboard back.

Setup installs the app under `%LOCALAPPDATA%\Programs\PC Protector` for the current Windows account. It copies previous settings, session data, known event IDs and archived HTML reports when the destination files are missing. Earlier reports retain their original wording. Setup replaces the previous standard startup entry and leaves the original data folder intact.

Closing the dashboard keeps the monitor running. Choose **Quit PC Protector** from Settings or the tray to stop it. To remove the installed app, use **Settings → Apps → Installed apps** in Windows. Uninstalling keeps your local settings and reports.

You can also launch `PC-Protector.exe` directly. Opening this file does not register it for startup. Enabling startup manually creates a stable copy in the installation directory if needed.

## Dashboard

- **Overview** shows processor and memory use, GPU temperature and power draw when available, and recent warnings or crashes. Switch **Top processes** between CPU and RAM to see the five largest users of each resource. Select **Optimize RAM** to trim eligible background processes.
- **Performance history** plots utilization percentages. Select **CPU**, **RAM** or **GPU** to change the visible lines. Choose **1 min**, **5 min** or **All** to show recent or all retained readings from this session. Hover for the nearest sample, click to pin it and click again to release. Pins expire when their reading leaves the time range. Missing sensors display a dash. The preview images use sample data.
- **Profiles** offers Gaming, Balanced, Quiet and Crash Watch. The first three also request a Windows power plan. Crash Watch leaves that plan unchanged. Choose **Customize** to change monitoring preferences. Editing a profile setting saves a **Custom** profile, available again through **Apply custom** after switching presets. Restoring it keeps the current Windows power plan.
- **Cleanup** scans selected temporary files and browser caches, with optional scheduling and separate memory tools.
- **System specs** lists processor, RAM, display adapters, Windows, motherboard and system drive details.
- **Diagnostics** opens the latest diagnosis, a 30-day history, local HTML reports and the reports folder. Findings are possible explanations for Windows events. A missing stop code alone cannot establish the cause.
- **Credits** links to the repository, project credits and bundled license notices.

### Cleanup

![Scan controls with sample data](previews/cleanup.png)

1. Under **Scan locations**, choose the current user's Windows Temp folder and individual Chrome, Edge, Brave or Firefox caches. Choose **Files older than** to set a minimum age of 2, 7, 14 or 30 days.
2. Select **Start scan**. The app [scans in the background](previews/scanning.png). Use **Cancel** to stop it. Review the [file counts and estimated size for each location](previews/scan.png). Manual scans always ask before deleting files.
3. For automatic scanning, choose **On launch**, **Daily** or **Weekly**. Daily and weekly scans run after 24 hours or seven days, including on the next launch if the app was closed. Schedules run while PC Protector is open or in the tray. Enable Windows startup separately if desired.

**Auto-remove files** is off by default. This is a separate, optional confirmation for permanent deletion after scheduled scans. Changing the schedule, locations or file age turns it off. A scan that hits the 10,000-file limit or reports a read error requires manual review. Removal skips locked files and rechecks file attributes and paths. Browser history, passwords and cookies are outside the selected cache folders.

### Crash history

![Crash timeline and diagnosis using a simulated event](previews/history.png)

Open **Diagnostics → View history** to explore the last 30 calendar days. Select a highlighted day, select it again to cycle through events, or use **Newer** and **Older**. A card identifies a blue screen, forced shutdown or unexpected shutdown, along with the stop code when available, nearby WHEA events and the Windows record ID. A timestamp marked **Restart** is the boot time when an estimated shutdown time was unavailable.

**Last reading** shows CPU use, RAM use and GPU temperature when a recent sample can be matched to the event. **Next cause** cycles through possible explanations and suggested checks. **Full report** opens an HTML report for the selected event in your browser. **Export HTML** saves a separate history report from the Windows System log. A stop code, nearby warning or high reading alone does not establish a cause.

### Preferences

| Section | Options |
| --- | --- |
| General | Windows startup, automatic RAM optimization, opening new crash details, interface animations |
| Monitoring | Sampling interval, in-memory history, hardware event checks, optimization threshold |
| Alerts | Memory usage, GPU temperature, ACPI temperature, battery level |

Settings save immediately. Windows animation preferences take priority. The dashboard stops animation timers when hidden or minimized.

### Memory tools

**Optimize RAM** targets large, lightly used background processes. Automatic optimization requires three consecutive readings at or above the selected threshold and waits at least ten minutes between attempts. **Clean RAM** trims a wider set of eligible working sets. **Deep clean** also requests administrator access to clear standby memory. Windows may reuse the memory soon after cleanup. Frequent trimming can make applications slower when they need to reload data.

### Reports and local data

PC Protector stores files in `%LOCALAPPDATA%\PCProtector`.

| Path | Contents |
| --- | --- |
| `config.json` | Profile, thresholds and preferences |
| `heartbeat.json` | Up to 300 recent readings with detailed process lists for the latest 12 |
| `incidents.json` | Acknowledged Windows event IDs, the latest diagnosis and up to 128 previous matched readings with their diagnoses |
| `Reports\` | HTML reports with system and process details |
| `pc-protector.log` | Local activity and errors |

The first run establishes a baseline from the Windows System event log. After a later unexpected shutdown, PC Protector checks for new events at startup. When enabled in General, it opens new crash details in the dashboard. Reports only include readings that can be associated with that session. An abrupt shutdown can lose the final sampling interval.

GPU telemetry reads the first NVIDIA adapter through the driver’s NVML library. The app falls back to the installed `nvidia-smi` utility if NVML is unavailable at launch. Sensor coverage varies by driver and device. Other adapters can still appear in System specs. ACPI readings depend on the hardware and may differ from the CPU package temperature. Review reports for personal information before sharing them.

## Command line

```powershell
.\dist\PC-Protector.exe --help
.\dist\PC-Protector.exe --status --no-open
.\dist\PC-Protector.exe --history --no-open
.\dist\PC-Protector.exe --test-crash --no-open
```

The test command analyzes the latest logged incident without triggering a crash. Other options include `--enable-startup`, `--disable-startup`, `--autostart`, `--optimize-ram`, `--clean-ram`, `--deep-clean` and `--profile` with `gaming`, `balanced`, `quiet` or `crash-watch`. Quit the running monitor before changing profiles from the command line.

## Build and test

Use a Windows x64 Rust toolchain and Inno Setup 6.7.4. The build script accepts `-Iscc PATH` for a custom compiler location, `-AppOnly` to skip packaging or `-Offline` for cached Cargo dependencies.

```powershell
$env:CARGO_TARGET_DIR = Join-Path $env:TEMP 'pc-protector-build'
cargo test --release --locked
.\build.ps1
```

Use `cargo test --release --locked render_previews -- --ignored --nocapture` to render the dashboard with synthetic readings in `target`. Run `cargo test --release --locked read_installed_gpu -- --ignored` only on a compatible NVIDIA system. The two distributable EXEs in `dist` are unsigned unless you sign them separately.

### Fonts, icons and notices

[Inter 4.1 and Inter Display](https://github.com/rsms/inter/releases/tag/v4.1) are embedded in the EXE and loaded privately for the dashboard. No system font installation is needed. The unmodified static fonts are distributed under the [SIL Open Font License 1.1](assets/fonts/LICENSE.txt).

[Lucide](https://lucide.dev/) 1.91.0 icons are compiled into the app as GDI+ paths. The original notices are in [assets/LUCIDE-LICENSE.txt](assets/LUCIDE-LICENSE.txt). No extra font, JavaScript runtime or network access is required by the app. To regenerate the vector data, install `svgpath@2.6.0` for Node.js and run `node tools/import-icons.cjs PATH_TO_EXTRACTED_LUCIDE_STATIC` using the `lucide-static@1.91.0` npm package.

Setup installs [LICENSES.txt](LICENSES.txt) with the app. The standalone executable also contains the notices. Use `PC-Protector.exe --licenses` from a console to read them.

## Contributing

Bug reports and pull requests are welcome. Include the Windows version, steps to reproduce the issue and the expected behavior. Remove personal data, local paths and process names from screenshots or diagnostic reports before posting them publicly.

## License

PC Protector is open source under the [MIT License](LICENSE). Third-party dependencies retain their respective licenses.
